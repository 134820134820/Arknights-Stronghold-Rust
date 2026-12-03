use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, Flag};
use simcore_model::combat::{DamageType, Status};

const BOND: &str = "arcaneShip";

#[derive(Debug)]
struct ArcaneUpgrade {
    reveal: bool,
    harmony: bool,
    shred: Option<ResistanceShred>,
}

#[derive(Debug)]
struct ResistanceShred {
    /// This player's own count reaches power_bond_char_cnt (area power = any player's).
    own_power: bool,
    per_hit: f64,
    floor: f64,
    floor_per_layer: f64,
    minimum: f64,
}

/// Each arcane player's [enemy] buff on this enemy keeps its own magic_resistance (by seat).
#[derive(Debug, Default)]
struct ArcaneRes(std::collections::BTreeMap<usize, f64>);

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let enemy = params(ctx.buffs, "act3autochess_bond_eff_arcane_power[enemy]")
        .ok_or_else(|| unsupported("synergy definition", BOND))?;
    let p = ctx.p;
    if p["atk_base"].is_null() || !p["base_damage_scale"].is_null() {
        return Err(unsupported("synergy upgrade", BOND));
    }
    let reveal = meets_count(ctx.bond, ctx.def, n(&p["power_bond_char_cnt"]));
    let shred = Some(ResistanceShred {
            own_power: meets_count(ctx.bond, ctx.def, n(&enemy["power_bond_char_cnt"])),
            per_hit: number(&enemy["magic_res_add"]).unwrap_or(-1.),
            floor: number(&enemy["magic_res_max_base"]).unwrap_or(-30.),
            floor_per_layer: n(&enemy["magic_res_max_per_stack"]),
            minimum: number(&enemy["magic_res_max_min"]).unwrap_or(-100.),
        });
    let rider = AdditionalArts {
        base: n(&p["atk_base"]),
        per_layer: n(&p["atk_per_stack"]),
        bond: BOND,
        tag: "bond:arcane",
    };
    for (i, unit) in ctx.definitions.iter().enumerate() {
        if ctx.member(unit) {
            effects.hit_modifiers_mut(i).additional_arts = Some(rider);
        }
    }
    if shred.is_some() || reveal {
        let harmony = enabled(&ctx.def["core"]) && effects.layers.is_active("maniShip");
        effects.seat_state.insert(ArcaneUpgrade {
            reveal,
            harmony,
            shred,
        });
    }
    Ok(())
}

/// act3autochess_bond_eff_arcane_power[enemy], one global buff per arcane player on every enemy. ON_BUFF_START
/// keeps it only when the largest arcane count in the field reaches power_bond_char_cnt
/// (_useMaxBondCharCntInCurArea). ON_TAKE_DAMAGE: any non-cancelled damage of mask ANY_ATTACK_EXCEPT_ELEMENT
/// (physical, arts, true), from any source or none (no source filter); floor = max(magic_res_max_min,
/// magic_res_max_base + magic_res_max_per_stack x layers), layers the field's largest (_useMaxBondStackCntInCurArea);
/// while the buff's magic_resistance is above the floor it becomes max(floor, value + magic_res_add), written as
/// MAGIC_RESISTANCE ADDITION. Upstream 8e0fbaa3 (1). [ASSUMED] HP loss is not a damage modifier.
fn shred(b: &mut Battle, target: usize, hit: &DamageEvent, _: f64) {
    let enemy = &b.actors()[target];
    if !enemy.is_enemy()
        || !enemy.alive
        || !matches!(hit.kind, DamageType::Phys | DamageType::Arts | DamageType::True)
        || hit.tags.contains(&"hpLoss")
        || hit.tags.contains(&simcore_engine::engine::CANCELLED)
    {
        return;
    }
    let mut seats = Vec::new();
    let (mut area_power, mut area_layers) = (false, 0_f64);
    for (seat, (effects, _)) in b.player_effect_rosters().enumerate() {
        if let Some(config) = effects.seat_state.get::<ArcaneUpgrade>().and_then(|s| s.shred.as_ref()) {
            area_power |= config.own_power;
            area_layers = area_layers.max(effects.layers.live(BOND));
            seats.push((seat, config.per_hit, config.floor, config.floor_per_layer, config.minimum));
        }
    }
    if !area_power {
        return;
    }
    let actor = b.actor_mut(target);
    let res = actor.content_mut().get_or_default::<ArcaneRes>();
    for &(seat, per_hit, floor, floor_per_layer, minimum) in &seats {
        let floor = minimum.max(floor + floor_per_layer * area_layers);
        let value = res.0.entry(seat).or_insert(0.);
        if *value > floor {
            *value = floor.max(*value + per_hit);
        }
    }
    let acc: f64 = res.0.values().sum();
    let effective = actor.base_defenses().1 + acc;
    let official = (100. - effective) / 100.;
    let engine = (100. - effective.clamp(0., 100.)) / 100.;
    let mut mods = json!({"resFlat": acc});
    if engine > 0. && (official - engine).abs() > 1e-9 {
        mods["artsTakenMul"] = json!(official / engine);
    }
    let mut buff = Buff::new("bond:arcane:res", mods);
    buff.persist = true;
    actor.put(buff);
}

fn additional_arts(b: &mut Battle, target: usize, event: &DamageEvent, _: f64) {
    let Some(source) = event.source else { return };
    let Some((effects, local)) = b.owner_effects(source) else {
        return;
    };
    let Some(config) = effects.hit_modifiers(local).additional_arts else {
        return;
    };
    // act3autochess_bond_eff_arcane ON_AFTER_OUTPUT_DAMAGE: element damage and damage over time pass too.
    if !b.actors()[target].is_enemy()
        || !b.actors()[target].is_alive()
        || !crate::non_addition_damage(event)
    {
        return;
    }
    let layers = effects.layers.live(config.bond);
    let amount = (config.base + config.per_layer * layers).abs() * b.actors()[source].attack();
    if amount > 0. {
        let mut rider = DamageEvent::new(Some(source), DamageType::Arts, amount);
        rider.attack_type = AttackType::Addition;
        rider.tags = vec!["addition", config.tag];
        b.deal_damage(target, rider);
    }
}

fn reveal(b: &mut Battle, target: usize) {
    let enemy = &b.actors()[target];
    if !enemy.is_enemy() || !enemy.alive || !enemy.flag(Flag::Stealth) {
        return;
    }
    if b.deployment_members(false).any(|(i, member)| {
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
            && b.inside_range(i, target, b.unextended_attack_grid(i))
    }) {
        let mut buff = Buff::new("bond:arcane:reveal", Value::Null);
        buff.left = 0.15;
        buff.flags = json!({"reveal": true});
        b.actor_mut(target).put(buff);
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        // installArcaneExtra follows the initial kits' damaged listeners.
        if b.player_effect_rosters().any(|(effects, _)| {
            effects
                .seat_state
                .get::<ArcaneUpgrade>()
                .is_some_and(|cfg| cfg.shred.as_ref().is_some_and(|s| s.own_power))
        }) {
            b.hooks_mut().on_damage_taken.on(0, false, shred);
        }
        // The addon installs its rider after core bond effects and before item effects.
        b.hooks_mut().on_damage_taken.on(0, false, additional_arts);
        if b.player_effect_rosters().any(|(effects, _)| {
            effects
                .seat_state
                .get::<ArcaneUpgrade>()
                .is_some_and(|cfg| cfg.reveal)
        }) {
            b.hooks_mut()
                .on_status_applied
                .on(0, false, |b, _, target, event, _| {
                    if event.status == Status::Stealth {
                        reveal(b, target);
                    }
                });
            b.every_effect(0.1, false, |b| {
                for i in 0..b.actors().len() {
                    reveal(b, i);
                }
                true
            });
        }
    });
}
