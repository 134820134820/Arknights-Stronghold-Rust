use super::*;
use simcore_engine::engine::hooks::{ON_CHANGE, Watch};
use simcore_engine::engine::{Actor, Battle, Buff, Flag, HeldClock, StatusEvent, SummonPlacement};
use simcore_engine::unit_content::{AttackWindup, UnitRow};
use simcore_model::{enemy_attack::enemy_attacks, wave_content::attack_timing_record};
use std::sync::{Arc, LazyLock};
use simcore_model::{combat::{Projectile, Status}, grid::Tile};

const BOND: &str = "kjeragShip";
const GIANT: &str = "enemy_9024_acsgnt";

// Combat ranges for blocking and changing form.
const SNOW_RADIUS: f64 = 1.5;
const SNOW_DELAY: f64 = 5.;
/// How near an enemy makes the walking form sit down.
const SIT_RADIUS: f64 = 0.8;
/// Reach of the seated form's power attack and of its splash.
const POWER_RADIUS: f64 = 1.1;
/// Movement speed of the walking form.
const GIANT_SPEED: f64 = 0.4;
/// How far the walking form reaches and looks for enemies.
const GIANT_RADIUS: f64 = 2.4;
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
        "profession":"TOKEN", "attackKind":"ranged", "projectile":"orb",
        "rangeGrid":[[0,0],[0,1]], "dmgType":"arts", "canHitFly":true, "splashRadius":1.1,
        "stats":{"maxHp":0,"atk":0,"def":600,"res":30,"aspd":100,"bat":3,"blockCnt":0,
                 "cost":10,"respawnTime":70,"spRecovery":1,"tauntLevel":0,"massLevel":5,"hpRecoveryPerSec":0}
    })));
    // The giant opens in its walking form, pursuing targets at speed 0.4 with a ranged Arts splash attack and
    // a range of 2.4 tiles. It paths like any other summon. The seated form stays in place.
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
            unit.profile.no_attack = false;
            unit.profile.splash_ground_only = true;
            unit.attack_windup = Some(attack_windup(false));
        },
    ) else {
        return;
    };
    let _ = battle.start_pursuit(unit, GIANT_RADIUS, GIANT_SPEED, false, false);
    let mut buff = Buff::new("bond:kjerag:noheal", json!({}));
    buff.flags = json!({"noHeal":true});
    buff.persist = true;
    battle.actor_mut(unit).put(buff);
    if let Some(kjerag) = battle
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<Kjerag>()
    {
        // SP: at most 18, 10 at the start, +1 per second.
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

/// The attack clips of the two forms.
fn attack_windup(snowy: bool) -> Arc<AttackWindup> {
    let default = if snowy {
        enemy_attacks(GIANT)[1].0
    } else {
        attack_timing_record(&json!({"T":2, "event":22. / 30., "wait":1, "mas":1, "model":2}))
    };
    Arc::new(AttackWindup { default, ..AttackWindup::default() })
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
    // The giant hits every target normally; the snowy mountain hits one ground enemy and splashes the others.
    // The new form's attack is ready at once.
    battle.set_pursuit_form(giant.unit, radius, block, |unit| {
        unit.attack_windup = Some(attack_windup(snowy));
        let profile = &mut unit.profile;
        profile.ground_only = snowy;
        profile.splash_dynamic = snowy;
        profile.projectile = if snowy { Projectile::None } else { Projectile::Orb };
    });
}

/// The walking form sits down for a ground enemy nobody blocks, which can be blocked and is not being lured.
fn sits_down_for(enemy: &Actor) -> bool {
    !enemy.is_flying()
        && enemy.blocker().is_none()
        && ![Flag::Unblockable, Flag::Levitate, Flag::Attract]
            .into_iter()
            .any(|flag| enemy.flag(flag))
}

/// The seated form's attack with a ground enemy within `POWER_RADIUS`: its splash takes frozen enemies alone. An
/// unfrozen main target takes the place of the last of them.
fn power_attack(battle: &Battle, giant: usize) -> Option<Vec<usize>> {
    let near = |j: usize, frozen: bool| {
        let mut list: Vec<_> = battle
            .foes_overlapping_circle(battle.actors()[j].position(), POWER_RADIUS)
            .into_iter()
            .filter(|&i| battle.can_target_with_profile(giant, i))
            .filter(|&i| !frozen || battle.actors()[i].flag(Flag::Freeze))
            .collect();
        battle.sort_enemy_targets(giant, &mut list, None);
        list
    };
    let held = battle.actors()[giant].blocked_enemies().iter().copied();
    let main = held
        .filter(|&j| battle.can_target_with_profile(giant, j))
        .chain(near(giant, false))
        .next()?;
    let mut splash = near(main, true);
    if !splash.contains(&main) {
        splash.pop();
    }
    splash.retain(|&j| j != main);
    splash.insert(0, main);
    Some(splash)
}

/// Returns when its next form or lure can come if nobody moves.
fn tick_giant(battle: &mut Battle, seat: usize, now: f64) -> f64 {
    let dt = battle.dt();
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
    let earned = -giant.clock.seconds + giant.clock.run(dt, tick, true);
    giant.sp = (giant.sp + earned).min(18.);
    let before = (giant.sp, giant.snowy);
    if can_act {
        if !giant.snowy {
            if battle.actors().iter().enumerate().any(|(i, e)| {
                e.overlaps_circle(x, y, SIT_RADIUS)
                    && sits_down_for(e)
                    && battle.can_target_with_profile(giant.unit, i)
            }) {
                set_form(battle, &mut giant, true);
            }
        } else if giant.sp >= giant.parameters.attract_cost - 1e-9 {
            // The pull takes fliers and leaders too.
            let near: Vec<_> = battle
                .actors()
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e.is_area_target() && !e.flag(Flag::Sleep) && e.body_near(x, y, SNOW_RADIUS)
                })
                .map(|(i, _)| i)
                .collect();
            if !near.is_empty() {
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
    h.on_before_attack.on(0, false, |battle, source, targets, _, profile| {
        let seated = battle.owner_effects(source).is_some_and(|(effects, _)| {
            let giant = effects.seat_state.get::<Kjerag>().and_then(|k| k.giant.as_ref());
            giant.is_some_and(|g| g.unit == source && g.snowy)
        });
        if let Some(power) = seated.then(|| power_attack(battle, source)).flatten() {
            *targets = power;
            profile.splash_radius = 0.;
        }
    });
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
        if let Some(giant) = kjerag.giant.as_ref().filter(|g| g.unit == source) {
            // The seated form's attack breaks the ice of all it hits, main target or splash, before their resistance
            // counts.
            if giant.snowy && frozen && hit.is_attack {
                hit.amount *= 3.5;
                battle.actor_mut(target).remove("freeze");
            }
        } else if kjerag.members.contains(&local) {
            let scale = kjerag.cold + kjerag.cold_per_layer * effects.layers.live(BOND);
            if kjerag.base > 0. && scale > 0. {
                hit.multiplier *= scale / kjerag.base;
            }
        }
    });
}
