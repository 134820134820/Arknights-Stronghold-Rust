use super::*;
use simcore_engine::engine::{Battle, DamageEvent, Flag};
use simcore_model::combat::DamageType;

#[derive(Clone, Copy, Debug)]
pub(super) enum Condition {
    SinceDeploy { window: f64, step: f64, decay: f64 },
    Chance(f64),
    Burst,
    Distant(f64),
    ResistibleEffect,
}

/// An attack bonus scales ATK before
/// DEF and RES. A damage bonus scales
/// the amount left after mitigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    AttackScale,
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
            // Both the initial and fading bonus scale damage after mitigation.
            stage: Stage::DamageScale,
        });
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        if !may_have_item::<ItemHit>(battle) {
            return;
        }
        let hooks = battle.hooks_mut();
        hooks
            .on_damage_calculate
            .from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_hooks::<ItemHit>().iter().any(|item| item.unit == local && item.stage == Stage::AttackScale)
        }), 0, false, |b, target, hit| scale(b, target, hit, Stage::AttackScale));
        hooks
            .on_damage_hit
            .from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_hooks::<ItemHit>().iter().any(|item| item.unit == local && item.stage == Stage::DamageScale)
        }), 0, false, |b, target, hit| scale(b, target, hit, Stage::DamageScale));
    });
}

fn scale(battle: &mut Battle, target: usize, hit: &mut DamageEvent, stage: Stage) {
    let Some(unit) = hit.source else { return };
    if hit.kind == DamageType::Element {
        return;
    }
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    // One list preserves grant order across items and duplicate copies.
    let len = effects.seat_hooks::<ItemHit>().len();
    for idx in 0..len {
        let Some((effects, _)) = battle.owner_effects(unit) else {
            return;
        };
        let item = effects.seat_hooks::<ItemHit>()[idx];
        if item.unit == local && item.stage == stage {
            let factor = item.multiplier(battle, unit, target);
            item.apply(hit, factor);
        }
    }
}

/// The full bonus lasts through the first fading interval. With a 15 s
/// initial duration and 0.5 s between reductions, the first damage_scale_minus
/// step falls at 15.5 s. Each subsequent interval applies another step.
fn flag_decay_steps(elapsed: f64, window: f64, step: f64) -> f64 {
    ((elapsed - window) / step + 1e-9).floor()
}

fn beyond((ax, ay): (f64, f64), (bx, by): (f64, f64), radius: f64) -> bool {
    let (dx, dy, r) = (ax as f32 - bx as f32, ay as f32 - by as f32, radius as f32);
    dx * dx + dy * dy > r * r
}

impl ItemHit {
    /// Each item specifies whether its bonus scales the attack or the resulting damage.
    fn apply(self, hit: &mut DamageEvent, factor: f64) {
        match self.stage {
            Stage::AttackScale => hit.amount *= factor,
            Stage::DamageScale => hit.multiplier *= factor,
        }
    }

    fn multiplier(self, battle: &mut Battle, unit: usize, target: usize) -> f64 {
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
            // Only hits on a target in elemental burst.
            Condition::Burst => {
                if foe.flag(Flag::BurstLock) {
                    self.scale
                } else {
                    1.
                }
            }
            Condition::Distant(radius) => {
                let (sx, sy) = source.position();
                let (tx, ty) = foe.position();
                if foe.is_enemy() && beyond((sx, sy), (tx, ty), radius) {
                    self.scale
                } else {
                    1.0
                }
            }
            Condition::ResistibleEffect => {
                if foe.buffs.iter().any(|buff| {
                    buff.resistible || matches!(buff.key.as_str(), "stun" | "slowdown")
                }) {
                    self.scale
                } else {
                    1.0
                }
            }
            Condition::Chance(probability) => {
                if probability >= 1.0 || battle.rng_draw() < probability {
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

    fn item(condition: Condition, stage: Stage) -> ItemHit {
        ItemHit {
            unit: 0,
            scale: 1.3,
            condition,
            stage,
        }
    }

    // The item determines the damage stage independently of
    // how it triggers. Attack bonuses precede defence and
    // damage bonuses follow it, including chance-based bonuses.
    #[test]
    fn class_item_hit_stage_follows_its_stage_field() {
        for (condition, stage) in [
            (Condition::Chance(0.3), Stage::AttackScale),
            (Condition::Chance(0.3), Stage::DamageScale),
            (Condition::Distant(3.), Stage::AttackScale),
            (Condition::Distant(3.), Stage::DamageScale),
        ] {
            let mut hit = DamageEvent::classified(Some(0), DamageType::Phys, 1000., simcore_engine::engine::DamagePath::NotApplicable, simcore_engine::engine::AttackType::Normal);
            item(condition, stage).apply(&mut hit, 1.3);
            match stage {
                Stage::AttackScale => assert_eq!((hit.amount, hit.multiplier), (1300., 1.)),
                Stage::DamageScale => assert_eq!((hit.amount, hit.multiplier), (1000., 1.3)),
            }
        }
    }

    // 精准狙击镜 leaves a target exactly 3 tiles away alone.
    #[test]
    fn scope_starts_past_its_radius() {
        assert!(!beyond((4., 10.), (7., 10.), 3.));
        assert!(!beyond((4., 10.), (4. + 0.1 * 30., 10.), 3.));
        assert!(!beyond((4., 10.), (6., 10.), 3.));
        assert!(beyond((4., 10.), (7.00001, 10.), 3.));
        assert!(beyond((4., 10.), (7., 10.01), 3.));
    }

    // 卡西米尔竞技旗 stays at 1.35 until 15.5 s, then loses 0.04 every 0.5 s.
    #[test]
    fn flag_decay_waits_one_interval() {
        assert_eq!(flag_decay_steps(15.2, 15., 0.5), 0.);
        assert_eq!(flag_decay_steps(15.5, 15., 0.5), 1.);
        assert_eq!(flag_decay_steps(15.9, 15., 0.5), 1.);
        assert_eq!(flag_decay_steps(16.0, 15., 0.5), 2.);
    }
}
