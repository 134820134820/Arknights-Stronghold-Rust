use super::*;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, SummonPlacement};
use simcore_engine::unit_content::UnitRow;
use std::sync::Arc;
use simcore_model::combat::DamageType;

// The power tier draws one of these with equal probability; the draw indexes this order.
const ELEMENTS: [&str; 5] = ["neural", "erosion", "burn", "apoptosis", "rampage"];
const BOND: &str = "yanShip";
const TAG: &str = "bond:yan";

fn layers(effects: &PlayerEffects) -> f64 {
    effects.layers.live(BOND)
}

#[derive(Debug)]
struct Yan {
    members: Vec<usize>,
    base: f64,
    per_layer: f64,
    pending: bool,
    element: Option<LayerScale>,
    recovery: Option<LayerScale>,
    summon: Option<Summon>,
}

impl Yan {
    fn modifiers(&self, layers: f64) -> Map<String, Value> {
        modifiers(self.base + self.per_layer * layers, 0., 0.)
    }
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Yan>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(index, _)| index)
        .collect();
    if members.is_empty() {
        return Ok(());
    }
    let mut yan = Yan {
        members,
        base: 0.,
        per_layer: 0.,
        pending: false,
        element: None,
        recovery: None,
        summon: None,
    };
    match ctx.effect_id {
        "bondeffect_yan" => {
            let bb = params(ctx.buffs, "act1autochess_bond_eff_yan")
                .ok_or_else(|| unsupported("Yan effect record", ctx.effect_id))?;
            let spawn = if n(&bb["power_bond_char_cnt"]) > 0. {
                bb
            } else {
                params(ctx.buffs, "act1autochess_bond_eff_yan[spawn]").unwrap_or(bb)
            };
            if meets_count(ctx.bond, ctx.def, n(&spawn["power_bond_char_cnt"])) {
                let definition = &ctx.def["summon"];
                if !definition.is_object() {
                    return Err(unsupported("Yan summon definition", ctx.effect_id));
                }
                let ex = meets_count(ctx.bond, ctx.def, n(&spawn["ex_bond_char_cnt"]));
                let raw = &definition["enemyRecord"];
                let limit = number(&raw["deployLimit"])
                    .or_else(|| number(&raw["stats"]["deployLimit"]))
                    .unwrap_or(2.)
                    .floor()
                    .max(1.) as usize;
                yan.summon = Some(Summon {
                    members: ctx
                        .definitions
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| ctx.own_member(d))
                        .map(|(i, _)| i)
                        .collect(),
                    def: Arc::new(UnitRow::new(definition.clone())),
                    count: limit.min(if ex { 2 } else { 1 }),
                    share: yanyou_share(ctx.def["description"].as_str().unwrap_or("")),
                    atk_mul: if ex {
                        number(&spawn["atk"]).unwrap_or(1.)
                    } else {
                        1.
                    },
                    taken: if ex {
                        (1. - n(&spawn["damage_resistance"])).max(0.)
                    } else {
                        1.
                    },
                });
            }
            yan.base = n(&bb["base_atk"]);
            yan.per_layer = n(&bb["atk_per_stack"]);
        }
        "bondeffect_yan_2" => {
            let bb = params(ctx.buffs, "act3autochess_bond_eff_yan")
                .ok_or_else(|| unsupported("Yan effect record", ctx.effect_id))?;
            yan.base = n(&bb["atk_base"]);
            yan.per_layer = n(&bb["atk_per_stack"]);
            if meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"])) {
                yan.element = Some(LayerScale::read(
                    bb,
                    "ex_atk_scale_base",
                    "ex_atk_scale_per_stack",
                    "ex_atk_scale_max",
                ));
            }
            if let Some(enemy) = params(ctx.buffs, "act3autochess_bond_eff_yan[enemy]")
                && meets_count(ctx.bond, ctx.def, n(&enemy["power_bond_char_cnt"]))
            {
                yan.recovery = Some(LayerScale::read(
                    enemy,
                    "ep_break_recover_speed_base",
                    "ep_break_recover_speed_per_stack",
                    "ep_break_recover_speed_max",
                ));
            }
        }
        _ => return Err(unsupported("Yan effect combination", ctx.effect_id)),
    }
    let mods = yan.modifiers(ctx.layers);
    for &i in &yan.members {
        push(&mut effects.buffs[i], TAG.into(), mods.clone());
    }
    effects.seat_state.insert(yan);
    Ok(())
}

#[derive(Debug)]
struct Summon {
    members: Vec<usize>,
    def: Arc<UnitRow>,
    count: usize,
    share: f64,
    atk_mul: f64,
    taken: f64,
}

// The share N% read from "总和的N%" in the text, 30% if absent or out of bounds.
fn yanyou_share(text: &str) -> f64 {
    text.split_once("总和的")
        .and_then(|(_, tail)| tail.trim_start().split_once('%'))
        .and_then(|(n, _)| n.trim().parse::<f64>().ok())
        .map(|n| n / 100.)
        .filter(|&n| n > 0. && n <= 10.)
        .unwrap_or(0.3)
}

fn collect_yan_stats(b: &mut Battle, seat: usize, start: usize) {
    let Some(cfg) = b
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<Yan>()
        .and_then(|v| v.summon.take())
    else {
        return;
    };
    let mut hp = 0.;
    let mut atk = 0.;
    for &i in &cfg.members {
        let a = &b.actors()[start + i];
        if a.is_operator() && a.alive && !a.hidden {
            hp += a.max_hp();
            atk += a.attack();
        }
    }
    if hp > 0. {
        spawn_yanyou(b, seat, &cfg, atk * cfg.share, hp * cfg.share);
    }
}

fn spawn_yanyou(b: &mut Battle, seat: usize, cfg: &Summon, atk: f64, hp: f64) {
    let mut taken = Vec::new();
    for _ in 0..cfg.count {
        let Some(p) = b.air_tile(seat, &taken) else {
            break;
        };
        taken.push(p);
        let Some(i) = b.spawn_defined_token(None, &cfg.def, p, SummonPlacement::Tile, |unit, _| {
            unit.stats.atk += atk;
            unit.stats.max_hp += hp;
        }) else {
            continue;
        };
        let mut mods = Map::new();
        if cfg.atk_mul >= 0. && cfg.atk_mul != 1. {
            mods.insert("atkMul".into(), json!(cfg.atk_mul));
        }
        if cfg.taken != 1. {
            mods.insert("dmgTakenMul".into(), json!(cfg.taken));
        }
        if !mods.is_empty() {
            let mut buff = Buff::new("bond:yanyou", Value::Object(mods));
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
        b.actor_mut(i).set_full();
    }
}
pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_battle_start.on(0, true, |b| b.at_auto_chess_mode_change(|battle| {
        let rosters: Vec<_> = battle
            .player_effect_rosters()
            .enumerate()
            .filter(|(_, (effects, _))| {
                effects
                    .seat_state
                    .get::<Yan>()
                    .is_some_and(|yan| yan.summon.is_some())
            })
            .map(|(seat, (_, roster))| (seat, roster.start))
            .collect();
        for (seat, start) in rosters {
            collect_yan_stats(battle, seat, start);
        }
    }));
    hooks
        .on_bond_layer_gain
        .on(-100, false, |battle, player, bond, _, _, _, _| {
            if bond != BOND {
                return;
            }
            // Each player on a shared (leader) field reads its own layers.
            let Some(seat) = battle.player_slot(player) else {
                return;
            };
            let Some(yan) = battle.field_effects_mut(seat).seat_state.get_mut::<Yan>() else {
                return;
            };
            if yan.pending {
                return;
            }
            // The live count changes after the hook returns.
            yan.pending = true;
            battle.after_effect(0., false, move |battle| {
                let start = battle.player_effect_roster(seat).1.start;
                let layers = layers(battle.field_effects(seat));
                let Some(yan) = battle.field_effects_mut(seat).seat_state.get_mut::<Yan>() else {
                    return;
                };
                yan.pending = false;
                let mods = Value::Object(yan.modifiers(layers));
                for i in yan.members.clone() {
                    let mut buff = Buff::new(TAG, mods.clone());
                    buff.persist = true;
                    battle.actor_mut(start + i).put(buff);
                }
            });
        });
    hooks.on_effect_setup.on(0, true, |battle| {
        if battle.player_effect_rosters().any(|(effects, _)| {
            effects
                .seat_state
                .get::<Yan>()
                .is_some_and(|yan| yan.element.is_some())
        }) {
            battle
                .hooks_mut()
                .on_damage_taken
                .on(0, false, apply_element_rider);
        }
    });
}

pub(super) fn install_timer(battle: &mut Battle, seat: usize) {
    if battle.field_effects(seat).seat_state.get::<Yan>().is_some_and(|yan| yan.recovery.is_some()) {
        battle.every_effect(0.5, false, move |battle| update_burst_recovery(battle, seat));
    }
}

fn apply_element_rider(battle: &mut Battle, target: usize, damage: &DamageEvent, _: f64) {
    let Some(source) = damage.source else { return };
    let target_actor = &battle.actors()[target];
    // Elemental damage and damage over time can trigger Yan's bonus.
    // Exclude damage originating from this bonus even when another effect
    // converts it to elemental damage, to prevent repeated triggers.
    if !target_actor.is_enemy()
        || !target_actor.alive
        || !crate::non_addition_damage(damage)
        || damage.tags.contains(&TAG)
    {
        return;
    }
    let Some((effects, local)) = battle.owner_effects(source) else {
        return;
    };
    let Some(scale) = effects
        .seat_state
        .get::<Yan>()
        .filter(|yan| yan.members.contains(&local))
        .and_then(|yan| yan.element.as_ref())
    else {
        return;
    };
    let value = scale.value(layers(effects));
    if value <= 0. {
        return;
    }
    let roll = (battle.rng_draw() * ELEMENTS.len() as f64).floor() as usize;
    let amount = value * battle.actors()[source].attack();
    let mut rider = DamageEvent::new(Some(source), DamageType::Element, amount);
    rider.element = Some(ELEMENTS[roll]);
    rider.tags.push(TAG);
    battle.deal_damage(target, rider);
}

fn update_burst_recovery(battle: &mut Battle, seat: usize) -> bool {
    let effects = battle.field_effects(seat);
    let Some(scale) = effects
        .seat_state
        .get::<Yan>()
        .and_then(|yan| yan.recovery.as_ref())
    else {
        return false;
    };
    let rate = scale.value(layers(effects));
    if rate > 0. {
        for actor in battle
            .actors_mut()
            .iter_mut()
            .filter(|a| a.is_enemy() && a.alive && a.flag(Flag::BurstLock))
        {
            let active: Vec<_> = actor
                .buffs()
                .iter()
                .filter(|buff| buff.flags["burstLock"] == true && buff.left.is_finite())
                .cloned()
                .collect();
            for mut buff in active {
                buff.left -= 0.5 * rate; // Shortens the burst's remaining duration.
                actor.put(buff);
            }
        }
    }
    true
}
