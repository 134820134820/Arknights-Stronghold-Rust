use super::*;
use simcore_engine::engine::hooks::{ON_CHANGE, Watch};
use simcore_engine::engine::{AttackType, Battle, Buff, Flag, HeldClock, StatusEvent, SummonPlacement};
use simcore_engine::unit_content::UnitRow;
use std::sync::LazyLock;
use simcore_model::{combat::Status, grid::Tile};

const BOND: &str = "kjeragShip";
const GIANT: &str = "enemy_9024_acsgnt";

// Combat ranges for blocking and changing form.
const GIANT_RADIUS: f64 = 2.4;
const SNOW_RADIUS: f64 = 1.5;
const SNOW_DELAY: f64 = 5.;
/// Enemy data enemy_9024_acsgnt: moveSpeed 0.4, rangeRadius 2.4 (the trace range of the walking form).
const GIANT_SPEED: f64 = 0.4;
const GIANT_TRACE_RANGE: f64 = 2.4;
const SEATED: &str = "bond:kjerag:seated";

#[derive(Debug)]
struct Kjerag {
    members: Vec<usize>,
    base: f64,
    cold: f64,
    cold_per_layer: f64,
    giant_parameters: Option<GiantParameters>,
    wind: Option<(f64, f64, f64)>,
    giant: Option<Giant>,
}

#[derive(Debug)]
struct Giant {
    unit: usize,
    parameters: GiantParameters,
    snowy: bool,
    sp: f64,
    /// The frames her SP has been counted for.
    clock: HeldClock,
    quiet_since: f64,
    lured: Vec<usize>,
}

#[derive(Clone, Copy, Debug)]
struct GiantParameters {
    attack: f64,
    hp: f64,
    layer_step: f64,
    seated_block: f64,
    attract_cost: f64,
}

impl GiantParameters {
    fn from_record(record: &Value) -> Self {
        let talent = &record["talents"]["bb"];
        let attract_cost = list(&record["skills"])
            .iter()
            .find(|skill| skill["prefabKey"] == "Attract")
            .and_then(|skill| number(&skill["spCost"]));
        // The defaults cover packs without the summon record.
        Self {
            attack: number(&record["stats"]["atk"]).unwrap_or(920.),
            hp: number(&record["stats"]["maxHp"]).unwrap_or(21_000.),
            layer_step: number(&talent["BondBuff.stackStep"])
                .filter(|step| *step > 0.)
                .unwrap_or(3.),
            seated_block: number(&talent["BlockEnemy.block_cnt"]).unwrap_or(3.),
            attract_cost: attract_cost.unwrap_or(18.),
        }
    }

    fn scaled_stats(self, layers: f64) -> (f64, f64) {
        // Start at +50% ATK. Each step adds 1% ATK and 2% HP.
        let steps = (layers / self.layer_step).floor();
        (
            self.attack * (1.5 + 0.01 * steps),
            self.hp * (1. + 0.02 * steps),
        )
    }
}

#[cfg(test)]
#[test]
fn regulation_giant_uses_the_supplied_enemy_record() {
    let fixture: Value =
        serde_json::from_str(include_str!("regulation_strategy_fixture.json")).unwrap();
    let v3 = GiantParameters::from_record(&fixture["giant"]);
    assert_eq!(v3.scaled_stats(10.), (2400., 39_600.));
    assert_eq!(v3.attract_cost, 14.);
    assert_eq!(v3.seated_block, 5.);

    let v2 = GiantParameters::from_record(&Value::Null);
    assert_eq!(v2.scaled_stats(10.), (920. * (1.5 + 0.01 * 3.), 22_260.));
    assert_eq!(v2.attract_cost, 18.);
    assert_eq!(v2.seated_block, 3.);
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Kjerag>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let legacy = ctx.effect_id == "bondeffect_kjerag";
    if !matches!(ctx.effect_id, "bondeffect_kjerag" | "bondeffect_kjerag_2") {
        return Err(unsupported("Kjerag effect combination", ctx.effect_id));
    }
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
    let bb = ctx.p;
    let power = params(ctx.buffs, "act3autochess_bond_eff_kjerag_power").unwrap_or(&Value::Null);
    let base = number(&bb["base_damage_scale"]).unwrap_or(1.);
    for &i in &members {
        let mut mods = Map::new();
        put(&mut mods, "dmgDealtMul", base);
        push(&mut effects.buffs[i], "bond:kjerag".into(), mods);
    }
    let powered = meets_count(
        ctx.bond,
        ctx.def,
        number(&power["power_bond_char_cnt"]).unwrap_or_else(|| n(&bb["power_bond_char_cnt"])),
    );
    let wind_interval = n(&bb["bond_eff_kjerag[storm].interval"]);
    effects.seat_state.insert(Kjerag {
        members,
        base,
        cold: number(&bb["base_ex_damage_scale"]).unwrap_or(base),
        cold_per_layer: n(&bb["ex_damage_scale_per_stack"]),
        giant_parameters: (powered && !legacy)
            .then(|| GiantParameters::from_record(&ctx.def["giant"])),
        wind: (powered && legacy && wind_interval > 0.).then(|| {
            (
                wind_interval,
                n(&bb["bond_eff_kjerag[storm].base_time"]),
                n(&bb["bond_eff_kjerag[storm].time_per_stack"]),
            )
        }),
        giant: None,
    });
    Ok(())
}

fn nearest_open(b: &Battle, (row, col): Tile) -> Option<Tile> {
    let grid = b.battlefield();
    let [r0, r1, c0, c1] = grid.rect;
    (r0..=r1)
        .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
        .filter(|&p| grid.ground_passable(p) && !b.reserved(p, None))
        .min_by_key(|&(r, c)| ((r - row).abs() + (c - col).abs(), r, c))
}

fn spawn_giant(battle: &mut Battle, seat: usize, start: usize) {
    let Some(kjerag) = battle
        .field_effects(seat)
        .seat_state
        .get::<Kjerag>()
    else {
        return;
    };
    let Some(parameters) = kjerag.giant_parameters else {
        return;
    };
    let Some(anchor) = kjerag
        .members
        .iter()
        .map(|&member| start + member)
        .filter(|&i| battle.actors()[i].alive)
        .max_by_key(|&i| battle.actors()[i].deployment())
    else {
        return;
    };
    let Some(tile) = nearest_open(battle, battle.actors()[anchor].tile()) else {
        return;
    };
    let (attack, hp) = parameters.scaled_stats(battle.field_effects(seat).layers.live(BOND));
    // The giant's combat stats as a summoned token.
    static GIANT_ROW: LazyLock<UnitRow> = LazyLock::new(|| UnitRow::new(json!({
        "id":GIANT, "charId":GIANT, "name":"“不眠雪山”", "type":"token",
        "profession":"TOKEN", "attackKind":"ranged", "projectile":"bolt",
        "rangeGrid":[[0,0],[0,1]], "dmgType":"arts", "canHitFly":true, "splashRadius":1.1,
        "stats":{"maxHp":0,"atk":0,"def":600,"res":30,"aspd":100,"bat":3,"blockCnt":0,
                 "cost":10,"respawnTime":70,"spRecovery":1,"tauntLevel":0,"massLevel":5,"hpRecoveryPerSec":0}
    })));
    // The giant opens in its walking form, pursuing targets at
    // speed 0.4 with a ranged Arts splash attack and a range
    // of 2.4 tiles. The simulation uses ordinary summon pursuit
    // to choose its path. The seated form stays in place.
    let Some(unit) = battle.spawn_defined_token(
        Some(anchor),
        &GIANT_ROW,
        tile,
        SummonPlacement::Mobile {
            x: f64::from(tile.1),
            y: f64::from(tile.0),
        },
        |unit, _| {
            unit.stats.max_hp = hp;
            unit.stats.atk = attack;
            unit.profile.radius = Some(GIANT_RADIUS);
        },
    ) else {
        return;
    };
    let _ = battle.start_pursuit(unit, GIANT_TRACE_RANGE, GIANT_SPEED, false, false);
    let mut buff = Buff::new("bond:kjerag:noheal", json!({}));
    buff.flags = json!({"noHeal":true});
    buff.persist = true;
    battle.actor_mut(unit).put(buff);
    if let Some(kjerag) = battle
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<Kjerag>()
    {
        // enemies.json SP controller: max 18, initial 10, +1/second.
        kjerag.giant = Some(Giant {
            unit,
            parameters,
            snowy: false,
            sp: 10.,
            clock: HeldClock::default(),
            quiet_since: 0.,
            lured: vec![],
        });
    }
    battle.every_owned_effect(unit, 1., false, move |b| {
        if !b.actors()[unit].alive {
            return false;
        }
        let (attack, hp) = parameters.scaled_stats(b.field_effects(seat).layers.live(BOND));
        b.actor_mut(unit).set_base_attack_and_hp(attack, hp);
        true
    });
    // Registered after the giant's initial deployment.
    battle
        .hooks_mut()
        .on_attack
        .on_owned(unit, 0, false, |b, source, _, _, _| {
            if b.hook_owner() != Some(source) {
                return;
            }
            let now = b.time();
            let seat = b.field_slot(source);
            if let Some(giant) = b
                .field_effects_mut(seat)
                .seat_state
                .get_mut::<Kjerag>()
                .and_then(|k| k.giant.as_mut())
                .filter(|g| g.unit == source)
            {
                giant.quiet_since = now;
            }
        });
}

/// 神迹之声 pulls a lured enemy to the centre of the giant's tile, and the lure ends when the enemy stands there.
/// Compare with the tile centre, not the giant's own position: the giant walks before it sits down and may rest
/// off centre, which would hold the lured enemies forever.
fn on_tile_centre((x, y): (f64, f64), (row, col): Tile) -> bool {
    (x - f64::from(col)).abs() < 1e-6 && (y - f64::from(row)).abs() < 1e-6
}

#[cfg(test)]
#[test]
fn a_lure_ends_on_the_giants_tile_centre_wherever_the_giant_stands() {
    // The giant sat down at (6.91, 9.0): its tile is row 9, column 7; the pull ends at (7.0, 9.0).
    assert!(on_tile_centre((7.0, 9.0), (9, 7)));
    assert!(!on_tile_centre((6.91, 9.0), (9, 7)));
    assert!(!on_tile_centre((7.4, 9.0), (9, 7)));
    assert!(!on_tile_centre((7.0, 8.5), (9, 7)));
}

fn set_form(battle: &mut Battle, giant: &mut Giant, snowy: bool) {
    giant.snowy = snowy;
    giant.quiet_since = battle.time();
    // The seated form stays still. Returning to giant form restores movement.
    if snowy {
        let mut seated = Buff::new(SEATED, json!({}));
        seated.flags = json!({"noMove": true});
        battle.actor_mut(giant.unit).put(seated);
    } else {
        battle.actor_mut(giant.unit).remove(SEATED);
    }
    let (radius, block) = if snowy {
        (SNOW_RADIUS, giant.parameters.seated_block)
    } else {
        (GIANT_RADIUS, 0.)
    };
    // As the giant, every target takes a normal hit; as the snowy mountain, it hits one target and
    // splashes the others.
    battle
        .actor_mut(giant.unit)
        .set_radial_attack_form(radius, block, snowy);
}

/// Returns when its next form or lure can come if nobody moves.
fn tick_giant(battle: &mut Battle, seat: usize, now: f64) -> f64 {
    let tick = battle.tick;
    let Some(mut giant) = battle
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<Kjerag>()
        .and_then(|k| k.giant.take())
    else {
        return ON_CHANGE;
    };
    let actor = &battle.actors()[giant.unit];
    let (x, y) = actor.position();
    let tile = actor.tile();
    let alive = actor.alive;
    let can_act = alive && !actor.is_hidden() && !actor.flag(Flag::Stun);
    giant.lured.retain(|&i| {
        let e = &battle.actors()[i];
        if !e.alive
            || !e
                .buffs()
                .iter()
                .any(|b| b.key == "attract" && b.source == Some(giant.unit))
        {
            return false;
        }
        if !alive || on_tile_centre(e.position(), tile) {
            battle.actor_mut(i).remove("attract");
            return false;
        }
        true
    });
    if !alive {
        return ON_CHANGE;
    }
    let earned = -giant.clock.seconds + giant.clock.run(tick, true);
    giant.sp = (giant.sp + earned).min(18.);
    let before = (giant.sp, giant.snowy);
    if can_act {
        // Both the form switch and the pull measure from centre to centre.
        let radius = if giant.snowy { 1.5 } else { 0.8 };
        if !giant.snowy || giant.sp >= giant.parameters.attract_cost - 1e-9 {
            let near: Vec<_> = battle
                .actors()
                .iter()
                .enumerate()
                .filter(|&(i, e)| {
                    e.body_near(x, y, radius)
                        && battle.can_target_with_profile(giant.unit, i)
                        && (!giant.snowy || !e.is_flying() && !e.is_boss())
                })
                .map(|(i, _)| i)
                .collect();
            if !near.is_empty() {
                if giant.snowy {
                    giant.sp = (giant.sp - giant.parameters.attract_cost).max(0.);
                    for i in near {
                        let mut event = StatusEvent::new(Status::Attract, 999.);
                        event.point = Some(tile);
                        if battle.apply_status(Some(giant.unit), i, event)
                            && !giant.lured.contains(&i)
                        {
                            giant.lured.push(i);
                        }
                    }
                } else {
                    set_form(battle, &mut giant, true);
                }
            }
        }
        if giant.snowy && now - giant.quiet_since >= SNOW_DELAY - 1e-9 {
            set_form(battle, &mut giant, false);
        }
    }
    if let Some(kjerag) = battle
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<Kjerag>()
    {
        let next = if (giant.sp, giant.snowy) != before {
            now
        } else if giant.snowy && can_act {
            let quiet = giant.quiet_since + SNOW_DELAY;
            let missing = giant.parameters.attract_cost - giant.sp;
            if missing > 1e-9 { quiet.min(now + missing) } else { quiet }
        } else {
            ON_CHANGE
        };
        kjerag.giant = Some(giant);
        return next;
    }
    ON_CHANGE
}

fn gust(b: &mut Battle, seat: usize, base: f64, per_layer: f64) {
    let duration = base + per_layer * b.field_effects(seat).layers.live(BOND);
    if duration <= 0. {
        return;
    }
    for i in 0..b.actors().len() {
        let target = &b.actors()[i];
        if target.is_enemy() && target.alive && !target.hidden {
            b.apply_status(None, i, StatusEvent::new(Status::Cold, duration));
        }
    }
}

pub(super) fn install_timer(b: &mut Battle, seat: usize) {
    if let Some((interval, base, per_layer)) = b.field_effects(seat).seat_state.get::<Kjerag>().and_then(|k| k.wind) {
        b.after_effect(interval, false, move |b| {
            gust(b, seat, base, per_layer);
            b.every_effect(interval, false, move |b| {
                gust(b, seat, base, per_layer);
                true
            });
        });
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_battle_start.on(0, true, |b| b.at_auto_chess_mode_change(|b| {
        let anchors: Vec<_> = b
            .player_effect_rosters()
            .map(|(_, roster)| roster.start)
            .collect();
        for (seat, first) in anchors.into_iter().enumerate() {
            spawn_giant(b, seat, first);
        }
        if !b.player_effect_rosters().any(|(effects, _)| {
            effects.seat_state.get::<Kjerag>().is_some_and(|kit| kit.giant.is_some())
        }) {
            return;
        }
        b.hooks_mut().on_tick.when(None, 0, Watch::ANYONE | Watch::PLACES, |b, now| {
            (0..b.player_effect_rosters().count())
                .map(|seat| tick_giant(b, seat, now))
                .fold(ON_CHANGE, f64::min)
        });
    }));
    h.on_damage_hit.on(0, false, |battle, target, hit| {
        let Some(source) = hit.source else { return };
        let enemy = &battle.actors()[target];
        if !enemy.is_enemy() || !enemy.alive {
            return;
        }
        let frozen = enemy.flag(Flag::Freeze);
        if !frozen && !enemy.flag(Flag::Cold) {
            return;
        }
        let Some((effects, local)) = battle.owner_effects(source) else {
            return;
        };
        let Some(kjerag) = effects.seat_state.get::<Kjerag>() else {
            return;
        };
        if kjerag.giant.as_ref().is_some_and(|g| g.unit == source) {
            // Only the seated form gains the main-hit bonus against
            // frozen targets. Splash damage uses its own scale.
            if kjerag.giant.as_ref().is_some_and(|g| g.snowy)
                && frozen
                && hit.is_attack
                && hit.attack_type == AttackType::Normal
            {
                hit.amount *= 3.5;
            }
        } else if kjerag.members.contains(&local) {
            let scale = kjerag.cold + kjerag.cold_per_layer * effects.layers.live(BOND);
            if kjerag.base > 0. && scale > 0. {
                hit.multiplier *= scale / kjerag.base;
            }
        }
    });
    h.on_attack_hit.on(0, false, |battle, source, target, _| {
        if battle.actors()[target].alive
            && battle.actors()[target].flag(Flag::Freeze)
            && battle
                .field_effects(battle.field_slot(source))
                .seat_state
                .get::<Kjerag>()
                .and_then(|k| k.giant.as_ref())
                .is_some_and(|g| g.unit == source && g.snowy)
        {
            battle.actor_mut(target).remove("freeze");
        }
    });
}
