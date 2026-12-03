// server/sim/content/bonds/{core,regulation}.js — installSargon and installSargon2.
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
const CHECK: f64 = 0.3;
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
    // V3_1 has neither the lend blackboard on the season record nor on its effects.
    if legacy && params(ctx.buffs, "act2autochess_bond_eff_sargon[share]").is_some() {
        return Err(unsupported("Sargon shadow equipment", ctx.effect_id));
    }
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
    let best = b
        .range_tiles_of(unit)
        .filter(|&p| !sand.tiles.contains(&p) && b.battlefield().walkable(p))
        .min_by_key(|&(r, c)| ((r - row).pow(2) + (c - col).pow(2), r, c));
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
        // [tile_buff][slow] creates [slow_down] (template slow_down -> slow_down[internal]): value = slow_down,
        // move_speed = attack_speed = -value x cur_stack_cnt (max_stack_cnt 1), both AttributeModifierWithBB
        // MULTIPLIER: the additive percentage layers movePct / aspdPct, summed with the target's other
        // MULTIPLIER modifiers (not a final x (1 - value), and not an attack-interval change).
        // The SLOW_DOWN attribute (MULTIPLIER) has no engine counterpart.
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
    let mut damage = DamageEvent::new(None, DamageType::Arts, amount);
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
        // The JS checker reads flight flags on entry and at its scheduled checks.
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
