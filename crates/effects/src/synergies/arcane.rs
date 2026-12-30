use super::*;
use simcore_engine::engine::hooks::Watch;
use simcore_engine::engine::{DamagePath, AttackType, Attr, Battle, Buff, DamageEvent, Flag};
use simcore_model::combat::{DamageType, Status};

const BOND: &str = "arcaneShip";
const REVEAL: &str = "bond:arcane:reveal";

#[derive(Debug)]
struct ArcaneUpgrade {
    members: Vec<usize>,
    /// Extra Arts damage per hit, as a share of the member's attack: base + per layer.
    rider: (f64, f64),
    reveal: bool,
    harmony: bool,
    shred: ResistanceShred,
}

#[derive(Clone, Copy, Debug)]
struct ResistanceShred {
    /// This player's own count reaches power_bond_char_cnt (area power = any player's).
    own_power: bool,
    per_hit: f64,
    floor: f64,
    floor_per_layer: f64,
    minimum: f64,
}

/// One running value per Arcane player, in the fixed order of the field's rules.
#[derive(Debug, Default)]
struct ArcaneRes(Vec<f64>);

impl ArcaneRes {
    fn apply_hit(&mut self, rules: &[(usize, ResistanceShred)], layers: f64) -> f64 {
        self.0.resize(rules.len(), 0.);
        let mut total = 0.;
        for (value, (_, rule)) in self.0.iter_mut().zip(rules) {
            let floor = rule.minimum.max(rule.floor + rule.floor_per_layer * layers);
            if *value > floor {
                *value = floor.max(*value + rule.per_hit);
            }
            total += *value;
        }
        total
    }
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<ArcaneUpgrade>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let enemy = params(ctx.buffs, "act3autochess_bond_eff_arcane_power[enemy]")
        .ok_or_else(|| unsupported("synergy definition", BOND))?;
    let p = ctx.p;
    if p["atk_base"].is_null() || !p["base_damage_scale"].is_null() {
        return Err(unsupported("synergy upgrade", BOND));
    }
    let reveal = meets_count(ctx.bond, ctx.def, n(&p["power_bond_char_cnt"]));
    let shred = ResistanceShred {
        own_power: meets_count(ctx.bond, ctx.def, n(&enemy["power_bond_char_cnt"])),
        per_hit: number(&enemy["magic_res_add"]).unwrap_or(-1.),
        floor: number(&enemy["magic_res_max_base"]).unwrap_or(-30.),
        floor_per_layer: n(&enemy["magic_res_max_per_stack"]),
        minimum: number(&enemy["magic_res_max_min"]).unwrap_or(-100.),
    };
    let members = ctx
        .definitions
        .iter()
        .enumerate()
        .filter_map(|(i, unit)| ctx.member(unit).then_some(i))
        .collect();
    let harmony = enabled(&ctx.def["core"]) && effects.layers.is_active("maniShip");
    effects.seat_state.insert(ArcaneUpgrade {
        members,
        rider: (n(&p["atk_base"]), n(&p["atk_per_stack"])),
        reveal,
        harmony,
        shred,
    });
    Ok(())
}

/// Each qualifying Arcane player can reduce an enemy's resistance once the highest Arcane member count on the
/// field reaches power_bond_char_cnt. Any uncancelled physical, Arts or true damage qualifies, even without an
/// attacker; direct HP loss does not. Each hit applies magic_res_add, up to a floor computed from the highest
/// Arcane layer count on the field.
fn shred(b: &mut Battle, target: usize, hit: &DamageEvent, rules: &[(usize, ResistanceShred)]) {
    let enemy = &b.actors()[target];
    if !enemy.is_enemy()
        || !enemy.alive
        || !matches!(
            hit.kind,
            DamageType::Phys | DamageType::Arts | DamageType::True
        )
        || hit
            .tags
            .iter()
            .any(|tag| matches!(*tag, "hpLoss" | simcore_engine::engine::CANCELLED))
    {
        return;
    }
    let area_layers = rules
        .iter()
        .map(|&(seat, _)| b.field_effects(seat).layers.live(BOND))
        .fold(0., f64::max);
    const KEY: &str = "bond:arcane:res";
    let actor = b.actor_mut(target);
    let fresh = actor.buff(KEY).is_none();
    let res = actor.content_mut().get_or_default::<ArcaneRes>();
    if fresh {
        res.0.clear();
    }
    let acc = res.apply_hit(rules, area_layers);
    actor.renew_stats(KEY, None, false, [(Attr::ResFlat, acc)]);
}

fn additional_arts(b: &mut Battle, target: usize, event: &DamageEvent) {
    let Some(source) = event.source else { return };
    let Some((effects, local)) = b.owner_effects(source) else {
        return;
    };
    let Some((base, per_layer)) = effects
        .seat_state
        .get::<ArcaneUpgrade>()
        .filter(|cfg| cfg.members.contains(&local))
        .map(|cfg| cfg.rider)
    else {
        return;
    };
    // Elemental damage and damage over time can also trigger the Arcane effect.
    if !b.actors()[target].is_enemy()
        || !b.actors()[target].is_alive()
        || !crate::non_addition_damage(event)
    {
        return;
    }
    let layers = effects.layers.live(BOND);
    let amount = (base + per_layer * layers).abs() * b.actors()[source].attack();
    if amount > 0. {
        let mut rider = DamageEvent::classified(
            Some(source), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Addition,
        );
        rider.tags = vec!["addition", "bond:arcane"];
        b.deal_damage(target, rider);
    }
}

fn reveal(b: &mut Battle, target: usize) {
    let enemy = &b.actors()[target];
    let seen = enemy.is_enemy()
        && enemy.alive
        && enemy.flag(Flag::Stealth)
        && b.active_pieces().any(|(i, member)| {
            !member.hidden
                && b.owner_effects(i).is_some_and(|(effects, _)| {
                    effects
                        .seat_state
                        .get::<ArcaneUpgrade>()
                        .is_some_and(|cfg| {
                            cfg.reveal
                                && member
                                    .bonds
                                    .iter()
                                    .any(|bond| bond == BOND || (cfg.harmony && bond == "maniShip"))
                        })
                })
                // Reveal covers the member's base attack tiles, without skill-specific grids or later attack
                // range extensions.
                && b.inside_range(i, target, b.unextended_attack_grid(i))
        });
    let buff = seen.then(|| {
        let mut buff = Buff::new(REVEAL, Value::Null);
        buff.flags = json!({"reveal": true});
        buff
    });
    b.hold_own_buff(target, REVEAL, buff);
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        if !installed::<ArcaneUpgrade>(b) {
            return;
        }
        let mut rules = Vec::new();
        let mut can_reveal = false;
        for (seat, (effects, _)) in b.player_effect_rosters().enumerate() {
            if let Some(cfg) = effects.seat_state.get::<ArcaneUpgrade>() {
                can_reveal |= cfg.reveal;
                rules.push((seat, cfg.shred));
            }
        }
        // Shred runs before the rider, including on the nested Arts hit.
        // Keep live layer counts and attack values inside the callbacks.
        let damage = &mut b.hooks_mut().on_damage_taken;
        if rules.iter().any(|(_, rule)| rule.own_power) {
            damage.to_actor(|b, i| b.actors()[i].is_enemy(), 0, false, move |b, target, hit, _| {
                shred(b, target, hit, &rules)
            });
        }
        damage.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_state.get::<ArcaneUpgrade>().is_some_and(|cfg| cfg.members.contains(&local))
        }), 0, false, |b, target, hit, _| additional_arts(b, target, hit));
        if can_reveal {
            b.hooks_mut()
                .on_status_applied
                .on(0, false, |b, _, target, event, _| {
                    if event.status == Status::Stealth {
                        reveal(b, target);
                    }
                });
            b.hooks_mut().on_tick.watch(None, Watch::ANYONE, |b, _| {
                for i in b.spawned_indices() {
                    let unit = &b.actors()[i];
                    if unit.flag(Flag::Stealth) || unit.buff(REVEAL).is_some() {
                        reveal(b, i);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_shred_keeps_each_seats_progress_as_layers_change() {
        let first = ResistanceShred {
            own_power: true,
            per_hit: -2.,
            floor: -2.,
            floor_per_layer: -1.,
            minimum: -5.,
        };
        let second = ResistanceShred {
            own_power: false,
            per_hit: -1.,
            floor: -4.,
            floor_per_layer: 0.,
            minimum: -10.,
        };
        let seats = [(1, first), (3, second)];
        let mut target = ArcaneRes::default();
        assert_eq!(target.apply_hit(&seats, 0.), -3.);
        assert_eq!(target.apply_hit(&seats, 0.), -4.);
        assert_eq!(target.apply_hit(&seats, 3.), -7.);
        // Losing temporary layers does not undo resistance already lost.
        assert_eq!(target.apply_hit(&seats, 0.), -8.);
        assert_eq!(target.apply_hit(&seats, 100.), -9.);
    }

    #[test]
    fn a_nested_rider_cannot_create_another_rider() {
        let mut hit = DamageEvent::classified(Some(0), DamageType::Arts, 10., DamagePath::NotApplicable, AttackType::Normal);
        assert!(crate::non_addition_damage(&hit));
        hit.attack_type = AttackType::Addition;
        assert!(!crate::non_addition_damage(&hit));
        hit.attack_type = AttackType::Normal;
        for tag in ["addition", "hpLoss", simcore_engine::engine::CANCELLED] {
            hit.tags = vec!["other", tag];
            assert!(!crate::non_addition_damage(&hit));
        }
        hit.tags.clear();
        hit.kind = DamageType::Element;
        assert!(!crate::non_addition_damage(&hit));
    }
}
