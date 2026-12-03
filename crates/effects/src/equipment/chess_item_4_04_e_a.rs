use super::*;
use simcore_engine::engine::{Battle, Flag};
use simcore_model::combat::DamageType;

#[derive(Clone, Copy, Debug)]
pub(super) enum Condition {
    SinceDeploy { window: f64, step: f64, decay: f64 },
    Chance(f64),
    Burst,
    Distant(f64),
    HardControl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// AtkScaleUp: hit.amount, before mitigation.
    AttackScale,
    /// DamageScale: hit.multiplier, after mitigation.
    DamageScale,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ItemHit {
    pub unit: usize,
    pub scale: f64,
    pub condition: Condition,
    pub stage: Stage,
}

pub(super) fn apply(unit: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    if let Some(p) = p {
        effects.add_seat_hook(ItemHit {
            unit,
            scale: number(&p["damage_scale"]).unwrap_or(1.0),
            condition: Condition::SinceDeploy {
                window: number(&p["interval"]).unwrap_or(15.0),
                step: number(&p["ex_interval"]).unwrap_or(0.5).max(0.1),
                decay: n(&p["damage_scale_minus"]),
            },
            // act2autochess_equip_acarm120_global_buff (and [ending]): DamageScale.
            stage: Stage::DamageScale,
        });
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        battle
            .hooks_mut()
            .on_damage_hit
            .on(0, false, |battle, target, hit| {
                let Some(unit) = hit.source else { return };
                if hit.kind == DamageType::Element {
                    return;
                }
                let item_proc = hit.tags.contains(&"item");
                let Some((effects, local)) = battle.owner_effects(unit) else {
                    return;
                };
                // One list preserves grant order across items and duplicate copies.
                let Some(items) = effects.seat_state.get::<Vec<ItemHit>>() else {
                    return;
                };
                let len = items.len();
                for idx in 0..len {
                    let Some((effects, _)) = battle.owner_effects(unit) else {
                        return;
                    };
                    let Some(item) = effects
                        .seat_state
                        .get::<Vec<ItemHit>>()
                        .and_then(|items| items.get(idx))
                        .copied()
                    else {
                        return;
                    };
                    if item.unit == local {
                        let factor = item.multiplier(battle, unit, target, item_proc);
                        item.apply(hit, factor);
                    }
                }
            });
    });
}

/// act2autochess_equip_acarm120_global_buff: at `interval` (15 s) the main buff creates [ending] and ends;
/// [ending] has waitFirstTriggerInterval true and triggers every ex_interval (0.5 s), each time adding
/// damage_scale_minus. So 15.0-15.5 s still has the full scale and the first step lands at 15.5 s.
fn flag_decay_steps(elapsed: f64, window: f64, step: f64) -> f64 {
    ((elapsed - window) / step + 1e-9).floor()
}

impl ItemHit {
    /// Each item sets `stage` from the node its template uses; the trigger condition does not decide it.
    fn apply(self, hit: &mut simcore_engine::engine::DamageEvent, factor: f64) {
        match self.stage {
            Stage::AttackScale => hit.amount *= factor,
            Stage::DamageScale => hit.multiplier *= factor,
        }
    }

    fn multiplier(self, battle: &mut Battle, unit: usize, target: usize, item_proc: bool) -> f64 {
        let source = &battle.actors()[unit];
        let foe = &battle.actors()[target];
        match self.condition {
            Condition::SinceDeploy {
                window,
                step,
                decay,
            } => {
                let elapsed = battle.time() - source.deployed_at();
                if elapsed <= window + 1e-9 {
                    self.scale
                } else if decay < 0.0 {
                    (self.scale + decay * flag_decay_steps(elapsed, window, step)).max(1.0)
                } else {
                    1.0
                }
            }
            Condition::Burst => {
                if !item_proc && battle.actors()[target].flag(Flag::BurstLock) {
                    self.scale
                } else {
                    1.
                }
            }
            Condition::Distant(radius) => {
                let (sx, sy) = source.position();
                let (tx, ty) = foe.position();
                if foe.is_enemy() && simcore_model::math::hypot(tx - sx, ty - sy) > radius + 1e-6 {
                    self.scale
                } else {
                    1.0
                }
            }
            Condition::HardControl => {
                if !item_proc
                    && (foe.flag(Flag::Freeze)
                        || foe.flag(Flag::Fear)
                        || foe.flag(Flag::Cold)
                        || foe.flag(Flag::Attract)
                        || foe.flag(Flag::Groundbind)
                        || foe.buffs.iter().any(|buff| buff.key == "stun"))
                {
                    self.scale
                } else {
                    1.0
                }
            }
            Condition::Chance(probability) => {
                if !item_proc && (probability >= 1.0 || battle.rng_draw() < probability) {
                    self.scale
                } else {
                    1.0
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_engine::engine::DamageEvent;

    fn item(condition: Condition, stage: Stage) -> ItemHit {
        ItemHit {
            unit: 0,
            scale: 1.3,
            condition,
            stage,
        }
    }

    #[test]
    fn class_item_hit_stage_follows_the_field_not_the_condition() {
        for (condition, stage) in [
            (Condition::Chance(0.3), Stage::AttackScale),
            (Condition::Chance(0.3), Stage::DamageScale),
            (Condition::Distant(3.), Stage::AttackScale),
            (Condition::Distant(3.), Stage::DamageScale),
        ] {
            let mut hit = DamageEvent::new(Some(0), DamageType::Phys, 1000.);
            item(condition, stage).apply(&mut hit, 1.3);
            match stage {
                Stage::AttackScale => assert_eq!((hit.amount, hit.multiplier), (1300., 1.)),
                Stage::DamageScale => assert_eq!((hit.amount, hit.multiplier), (1000., 1.3)),
            }
        }
    }

    #[test]
    fn flag_decay_waits_one_interval() {
        assert_eq!(flag_decay_steps(15.2, 15., 0.5), 0.);
        assert_eq!(flag_decay_steps(15.5, 15., 0.5), 1.);
        assert_eq!(flag_decay_steps(15.9, 15., 0.5), 1.);
        assert_eq!(flag_decay_steps(16.0, 15., 0.5), 2.);
    }
}
