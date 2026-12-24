use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, StatusEvent};
use simcore_model::{
    combat::{DamageType, Status},
    unit_content::SkillContent,
};
use std::collections::BTreeMap;

const BOND: &str = "sargonShip";
const STACK: &str = "bond:sargon";
const ATK: &str = "bond:sargon:atk";
const CHECK: f64 = 0.3; // Seconds between checks of who stands on the sand.
const BOOSTED_INTERVAL: f64 = 1.;

#[derive(Debug)]
struct Sargon {
    members: Vec<usize>,
    duration: f64,
    duration_per_layer: f64,
    max_stacks: usize,
    aspd: f64,
    legacy_attack: Option<f64>,
    sand: Option<Quicksand>,
}

#[derive(Debug)]
struct Quicksand {
    tiles: HashSet<Tile>,
    slow: LayerScale,
    damage: LayerScale,
    boosted: LayerScale,
    first_damage: f64,
    interval: f64,
    bind: f64,
}

#[derive(Clone, Copy, Debug)]
struct SandTimers {
    check: f64,
    damage: f64,
    boosted: f64,
}

#[derive(Debug, Default)]
struct OnSand(BTreeMap<usize, SandTimers>);

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Sargon>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let legacy = ctx.effect_id == "bondeffect_sargon";
    let bb = match ctx.effect_id {
        "bondeffect_sargon" => params(ctx.buffs, "act1autochess_bond_eff_sargon"),
        "bondeffect_sargon_2" => params(ctx.buffs, "act3autochess_bond_eff_sargon"),
        _ => None,
    }
    .ok_or_else(|| unsupported("Sargon effect record", ctx.effect_id))?;
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(i, _)| i)
        .collect();
    if members.is_empty() {
        return Ok(());
    }
    let need = if legacy {
        number(&bb["power_bond_char_cnt"]).unwrap_or(6.)
    } else {
        params(ctx.buffs, "act3autochess_bond_eff_sargon_power")
            .map_or(0., |power| n(&power["power_bond_char_cnt"]))
    };
    let power = meets_count(ctx.bond, ctx.def, need);
    let sand = if power && !legacy {
        let tile = params(
            ctx.buffs,
            "act3autochess_bond_eff_sargon_power[tile_listener]",
        )
        .ok_or_else(|| unsupported("Sargon tile definition", ctx.effect_id))?;
        Some(Quicksand::read(tile))
    } else {
        None
    };
    effects.seat_state.insert(Sargon {
        members,
        duration: n(&bb["base_time"]),
        duration_per_layer: n(&bb["time_per_stack"]),
        max_stacks: number(&bb["max_buff_stack_cnt"])
            .unwrap_or(25.)
            .floor()
            .max(1.) as usize,
        aspd: n(&bb["base_attack_speed"]),
        legacy_attack: (legacy && power).then(|| n(&bb["base_atk"])),
        sand,
    });
    Ok(())
}

impl Quicksand {
    fn read(tile: &Value) -> Self {
        let key = |kind, suffix| {
            format!("act3autochess_bond_eff_sargon_power[tile_buff][{kind}].{suffix}")
        };
        let damage = |kind| {
            LayerScale::read(
                tile,
                &key(kind, "magic_damage_base"),
                &key(kind, "magic_damage_per_stack"),
                &key(kind, "magic_damage_max"),
            )
        };
        let interval = number(&tile[key("mag_damage", "interval")]).unwrap_or(5.);
        Self {
            tiles: HashSet::new(),
            slow: LayerScale::read(
                tile,
                &key("slow", "slow_base"),
                &key("slow", "slow_per_stack"),
                &key("slow", "slow_max"),
            ),
            damage: damage("mag_damage"),
            boosted: damage("mag_damage_2"),
            first_damage: number(&tile[key("mag_damage", "first_trigger_interval")])
                .unwrap_or(interval),
            interval,
            bind: n(&tile[key("mag_damage", "unmovable_duration")]),
        }
    }
}

fn on_field(actor: &Actor) -> bool {
    actor.alive && !actor.is_hidden()
}

fn skill_start(b: &mut Battle, unit: usize, _: &SkillContent) {
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let Some(sargon) = effects
        .seat_state
        .get::<Sargon>()
        .filter(|s| s.members.contains(&local))
    else {
        return;
    };
    let duration = sargon.duration + sargon.duration_per_layer * effects.layers.live(BOND);
    let start = unit - local;
    let aspd = sargon.aspd;
    let cap = sargon.max_stacks;
    let legacy_attack = sargon.legacy_attack;
    let members = sargon.members.clone();
    if duration > 0. {
        for i in members.into_iter().map(|i| start + i) {
            if !on_field(&b.actors()[i]) {
                continue;
            }
            let mut buff = Buff::new(STACK, json!({"aspd":aspd}));
            buff.left = duration;
            if legacy_attack.is_some() {
                buff.on_expire = Some(|b, i, _| {
                    if let Some(amount) = b
                        .owner_effects(i)
                        .and_then(|(effects, _)| effects.seat_state.get::<Sargon>()?.legacy_attack)
                    {
                        sync_attack(b.actor_mut(i), amount);
                    }
                });
            }
            buff.independent_limit = Some(cap);
            b.actor_mut(i).put(buff);
            if let Some(amount) = legacy_attack {
                sync_attack(b.actor_mut(i), amount);
            }
        }
    }
    make_sand(b, b.field_slot(unit), unit);
}

fn sync_attack(actor: &mut Actor, amount: f64) {
    let count = actor.buffs().iter().filter(|b| b.key == STACK).count();
    if actor.alive && count > 0 {
        actor.put(Buff::new(
            ATK,
            Value::Object(modifiers(amount * count as f64, 0., 0.)),
        ));
    } else {
        actor.remove(ATK);
    }
}

fn make_sand(b: &mut Battle, seat: usize, unit: usize) {
    let Some(sand) = b
        .field_effects(seat)
        .seat_state
        .get::<Sargon>()
        .and_then(|s| s.sand.as_ref())
    else {
        return;
    };
    let actor = &b.actors()[unit];
    if !on_field(actor) {
        return;
    }
    let (row, col) = actor.tile();
    // The first walkable tile of the attack range without sand, in the range's listed order, at the least
    // Manhattan distance from the caster's tile.
    let best = b
        .range_tiles_of(unit)
        .filter(|&p| !sand.tiles.contains(&p) && b.battlefield().walkable(p))
        .min_by_key(|&(r, c)| (r - row).abs() + (c - col).abs());
    if let Some(best) = best
        && let Some(sand) = b
            .field_effects_mut(seat)
            .seat_state
            .get_mut::<Sargon>()
            .and_then(|s| s.sand.as_mut())
    {
        sand.tiles.insert(best);
    }
}

fn boosted(b: &Battle, seat: usize, start: usize, enemy: usize) -> bool {
    b.field_effects(seat)
        .seat_state
        .get::<Sargon>()
        .is_some_and(|s| {
            s.members.iter().map(|i| start + i).any(|i| {
                let member = &b.actors()[i];
                on_field(member) && member.active && b.body_in_current_range(i, enemy)
            })
        })
}

fn slow(b: &mut Battle, enemy: usize, value: f64, boosted: bool) {
    let value = if boosted { value + value } else { value };
    if value > 0. {
        // The tile slow reduces movement and
        // attack speed by the same percentage.
        // It has at most one stack and adds to
        // other percentage modifiers for each stat.
        // It leaves the base attack interval unchanged.
        b.apply_strongest(
            enemy,
            "slowdown",
            CHECK + 1. / 60.,
            value,
            json!({"movePct": -value, "aspdPct": -value}),
            None,
        );
    }
}

fn hit(b: &mut Battle, enemy: usize, amount: f64) {
    let mut damage = DamageEvent::sourceless(DamageType::Arts, amount, None, None);
    damage.attack_type = AttackType::Buff;
    damage.tags = vec!["bond:sargon", "periodic"];
    b.deal_damage(enemy, damage);
}

fn tick_seat(b: &mut Battle, time: f64, seat: usize, start: usize) {
    let effects = b.field_effects(seat);
    let Some(sand) = effects
        .seat_state
        .get::<Sargon>()
        .and_then(|s| s.sand.as_ref())
        .filter(|s| !s.tiles.is_empty())
    else {
        return;
    };
    let layers = effects.layers.live(BOND);
    let (base_slow, boosted_damage, damage) = (
        sand.slow.value(layers),
        sand.boosted.value(layers),
        sand.damage.value(layers),
    );
    let (interval, first, bind) = (sand.interval, sand.first_damage, sand.bind);
    let now = time + 1e-9;
    for i in 0..b.actors().len() {
        let e = &b.actors()[i];
        if !e.is_enemy() || !e.alive {
            continue;
        }
        let timers = e
            .content()
            .get::<OnSand>()
            .and_then(|s| s.0.get(&seat).copied());
        // Flight is read on entry and at the scheduled checks only.
        let on_sand = timers.is_none_or(|timers| now >= timers.check)
            && !e.is_flying()
            && center_tile(e).is_some_and(|p| {
                b.field_effects(seat)
                    .seat_state
                    .get::<Sargon>()
                    .and_then(|s| s.sand.as_ref())
                    .is_some_and(|s| s.tiles.contains(&p))
            });
        let Some(mut timers) = timers else {
            if on_sand {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<OnSand>()
                    .0
                    .insert(
                        seat,
                        SandTimers {
                            check: time + CHECK,
                            damage: time + first,
                            boosted: time + BOOSTED_INTERVAL,
                        },
                    );
                slow(b, i, base_slow, boosted(b, seat, start, i));
            }
            continue;
        };
        if now >= timers.check {
            if !on_sand {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<OnSand>()
                    .0
                    .remove(&seat);
                continue;
            }
            timers.check += CHECK;
            slow(b, i, base_slow, boosted(b, seat, start, i));
        }
        if now >= timers.boosted {
            timers.boosted += BOOSTED_INTERVAL;
            if boosted_damage > 0. && boosted(b, seat, start, i) {
                hit(b, i, boosted_damage)
            }
        }
        if b.actors()[i].alive && interval > 0. && now >= timers.damage {
            timers.damage += interval;
            if bind > 0. {
                b.apply_status(None, i, StatusEvent::new(Status::Bind, bind));
            }
            if damage > 0. && b.actors()[i].alive {
                hit(b, i, damage)
            }
        }
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<OnSand>()
            .0
            .insert(seat, timers);
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    // Registered at effect setup so that the bond runs after the initial unit kits and devices.
    h.on_effect_setup.on(0, true, |b| {
        if b.player_effect_rosters()
            .any(|(effects, _)| effects.seat_state.get::<Sargon>().is_some())
        {
            let hooks = b.hooks_mut();
            hooks.on_skill_start.on(0, false, skill_start);
            hooks.on_tick.on(0, false, |b, time| {
                for seat in 0..b.player_effect_rosters().count() {
                    let (_, roster) = b.player_effect_roster(seat);
                    tick_seat(b, time, seat, roster.start);
                }
            });
        }
    });
}

#[cfg(test)]
#[test]
fn sand_appears_at_six_members_with_boosted_damage() {
    let row: Value = serde_json::from_str(include_str!("sargon_effects_fixture.json")).unwrap();
        let members = list(&row["members"]);
        assert_eq!(members.len(), 6);
        let units: Map<String, Value> = members.iter()
            .map(|id| (s(id).into(), json!({"synergies":[BOND]})))
            .collect();
        let data = json!({
            "family": "regulation",
            "synergies": {BOND: {
                "effect_id": row["effect_id"], "thresholds": row["thresholds"], "buffs": row["buffs"],
            }},
            "units": units,
        });
        for count in [5, 6] {
            let player = json!({
                "units": members[..count].iter().map(|id| json!({"chessId":id})).collect::<Vec<_>>(),
                "bonds": {BOND: {"active":true, "count":count, "tier":count / 3, "layers":50}},
            });
            let resolved = vec![json!({}); count];
            let effects = crate::prepare_player(&player, &data, &resolved, true).unwrap();
            let sand = effects.seat_state.get::<Sargon>().unwrap().sand.as_ref();
            if count == 5 {
                assert!(sand.is_none());
            } else {
                let sand = sand.unwrap();
                let layers = effects.layers.live(BOND);
                assert_eq!(sand.boosted.value(layers), 1600.);
                assert_eq!(sand.damage.value(layers), 6250.);
                assert_eq!((sand.first_damage, sand.interval, sand.bind), (5., 5., 1.));
            }
        }
}
