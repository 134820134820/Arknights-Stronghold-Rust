//! The abilities of single enemies, each in a small field of its own: when they act, on whom and with what damage.
use crate::combat_events::{OP, SLIME, until};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{AttackType, Battle, Buff, RedeployCost};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
pub(crate) struct Blow {
    pub(crate) time: f64,
    pub(crate) source: Option<usize>,
    pub(crate) target: usize,
    pub(crate) amount: f64,
    pub(crate) attack: bool,
    pub(crate) no_sp: bool,
    pub(crate) kind: AttackType,
    pub(crate) tags: Vec<&'static str>,
}
#[derive(Debug, Default)]
struct Blows(Vec<Blow>);

/// Record every damage event from now on.
fn record(b: &mut Battle) {
    b.hooks_mut().on_damage_taken.on(0, false, |b, target, d, _| {
        let blow = Blow {
            time: b.time(),
            source: d.source,
            target,
            amount: d.amount,
            attack: d.is_attack(),
            no_sp: d.no_sp,
            kind: d.attack_type,
            tags: d.tags.clone(),
        };
        b.content_mut().get_or_default::<Blows>().0.push(blow);
    });
}

pub(crate) fn blows(b: &Battle, want: impl Fn(&Blow) -> bool) -> Vec<Blow> {
    b.content().get::<Blows>().map_or_else(Vec::new, |l| l.0.iter().filter(|h| want(h)).cloned().collect())
}

fn step(b: &mut Battle) {
    support::step(b).unwrap();
}

pub(crate) fn wait(b: &mut Battle, limit: f64, ready: impl Fn(&Battle) -> bool) -> f64 {
    let end = b.time() + limit;
    while !ready(b) {
        assert!(b.time() < end, "nothing within {limit} s");
        step(b);
    }
    b.time()
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|v| v.key == key)
}

fn hold(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:hold", Value::Null);
    buff.persist = true;
    buff.flags = flags;
    b.actor_mut(i).put(buff);
}

/// The operators `units` that neither hurt nor die, and `enemies`, coming in this order and each held at its (x, y).
pub(crate) fn duel(units: &[(i64, i64)], enemies: &[(&str, (f64, f64))], edit: impl Fn(&mut Value)) -> (Battle, Vec<usize>) {
    duel_on(units, enemies, edit, |_| {})
}

fn away_from_crate(spec: &mut Value) {
    spec["routes"][0]["start"] = json!([10, 4]);
}

/// `duel` with the resolved field changed by `ground`.
fn duel_on(
    units: &[(i64, i64)],
    enemies: &[(&str, (f64, f64))],
    edit: impl Fn(&mut Value),
    ground: impl Fn(&mut Value),
) -> (Battle, Vec<usize>) {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units
        .iter()
        .enumerate()
        .map(|(i, (row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": OP, "row": row, "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["spawns"] = enemies
        .iter()
        .enumerate()
        .map(|(k, (key, _))| json!({"time": k, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}))
        .collect();
    edit(&mut spec);
    let mut data = crate::resolve(&spec);
    ground(&mut data);
    let mut b = support::build(&spec, &data).unwrap();
    record(&mut b);
    for i in 0..units.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    let mut found: Vec<usize> = Vec::new();
    while found.len() < enemies.len() {
        assert!(b.time() < 10., "only {found:?} came");
        step(&mut b);
        let (key, at) = enemies[found.len()];
        if let Some(i) = (0..b.actors().len()).find(|&i| b.actors()[i].key() == key && !found.contains(&i)) {
            b.actor_mut(i).set_position(at);
            hold(&mut b, i, json!({"noMove": true}));
            found.push(i);
        }
    }
    (b, found)
}

fn kill(b: &mut Battle, i: usize) {
    b.lose_hp(i, 1e9, Some(0), &[]);
    assert!(!b.actors()[i].is_alive());
}

// The cloud's first hit waits a second past the death, by when the dead enemy has been recycled.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_poison_cloud_strikes_without_a_source_and_gives_no_sp() {
    let (mut b, e) = duel(&[(9, 9)], &[("enemy_9006_actoxi", (9., 9.)), (SLIME, (5., 9.))], |_| {});
    kill(&mut b, e[0]);
    let at = b.time() + 5.;
    until(&mut b, at);
    let hits = blows(&b, |h| h.tags.contains(&"poison"));
    assert!(!hits.is_empty(), "{:?}", blows(&b, |_| true));
    assert!(hits.iter().all(|h| h.source.is_none() && h.no_sp && h.kind == AttackType::Buff), "{hits:?}");
}

const SEED: &str = "enemy_10065_ftzlc";
const VINE: &str = "enemy_10067_ftsjc";

/// A seed blocked by an operator, killed at `dies` seconds, with a vine fighting another `gap` tiles away: the seed's
/// blast.
fn seed_blast(gap: f64, dies: f64) -> (Vec<Blow>, f64) {
    let (mut b, e) = duel(&[(9, 9), (9, 8)], &[(SEED, (9., 9.)), (VINE, (9. - gap, 9.))], |_| {});
    let at = b.time() + dies;
    until(&mut b, at);
    kill(&mut b, e[0]);
    let died = b.time();
    until(&mut b, died + 2.);
    (blows(&b, |h| h.source == Some(e[0]) && h.target == 0 && !h.attack), died)
}

// A seed catches fire within half a tile of a burning vine.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seed_catches_fire_beside_a_vine_and_not_from_its_attacks() {
    assert_eq!(seed_blast(1., 12.).0.len(), 0);
    assert_eq!(seed_blast(0.2, 0.5).0.len(), 0);
    let (hits, _) = seed_blast(0.2, 1.2);
    assert_eq!(hits.len(), 1, "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seed_catching_fire_stands_and_a_stun_sets_it_alight_at_once() {
    let (mut b, e) = duel(&[(9, 9)], &[(SEED, (9., 9.)), (VINE, (8.8, 9.))], |_| {});
    let at = b.time() + 0.3;
    until(&mut b, at);
    assert_eq!(b.actors()[e[0]].enemy_mode(), 0);
    b.status(0, e[0], Status::Stun, 1.);
    step(&mut b);
    step(&mut b);
    assert_eq!(b.actors()[e[0]].enemy_mode(), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_death_blast_comes_as_its_projectile_ends() {
    let (hits, died) = seed_blast(0.2, 3.);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!((hits[0].time - died - 0.4).abs() < 0.05, "{died} {hits:?}");
    let (mut b, e) = duel(&[(9, 9)], &[("enemy_1021_bslime", (9., 9.)), (SLIME, (5., 9.))], |_| {});
    kill(&mut b, e[0]);
    let died = b.time();
    until(&mut b, died + 2.);
    let hits = blows(&b, |h| h.source == Some(e[0]) && h.target == 0 && !h.attack);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!((hits[0].time - died - 1.).abs() < 0.05, "{died} {hits:?}");
}

const PRISONER: &str = "enemy_1116_liprr";

fn landed_until_free(poke: impl Fn(&mut Battle, usize)) -> Vec<f64> {
    let (mut b, e) = duel(&[(9, 9)], &[(PRISONER, (9., 9.))], |_| {});
    while !has(&b, e[0], "ab:liberty") {
        assert!(b.time() < 120. && b.result.is_none(), "never free");
        poke(&mut b, e[0]);
        step(&mut b);
    }
    assert_eq!(b.actors()[e[0]].enemy_mode(), 2);
    blows(&b, |h| h.source == Some(e[0]) && h.attack).iter().map(|h| h.time).collect()
}

// The fourth attack releases the prisoner at cast start.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_prisoner_counts_its_attacks_as_they_begin() {
    let landed = landed_until_free(|_, _| {});
    assert_eq!(landed.len(), 3);
    let cut = landed_until_free(|b, i| {
        if (b.time() - (landed[0] - 0.1)).abs() < 0.5 / 30. {
            b.status(0, i, Status::Stun, 0.5);
        }
    });
    assert_eq!(cut.len(), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_palsied_prisoner_is_still_freed_by_its_last_attack() {
    let landed = landed_until_free(|b, i| {
        if blows(b, |h| h.source == Some(i) && h.attack).len() == 3 && !has(b, i, "palsy") {
            b.apply_palsy(Some(0), i, 5);
        }
    });
    assert_eq!(landed.len(), 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_cross_bomb_blast_uses_the_configured_radius() {
    const GUARD: &str = "enemy_1409_bdguad_2";
    let struck = |range: f64| {
        let (mut b, e) = duel(&[(9, 7), (11, 7)], &[(GUARD, (9., 9.))], |spec| {
            spec["enemyOverrides"] = json!({GUARD: {"skills": [{"prefabKey": "CrossBomb", "priority": 0, "cooldown": 15,
                "initCooldown": 2, "spCost": 0, "bb": {"projectile_range": range, "times": 2, "atk_scale": 0.4}}]}});
        });
        let at = b.time() + 7.;
        until(&mut b, at);
        let hits = blows(&b, |h| h.source == Some(e[0]) && !h.attack);
        [0, 1].map(|j| hits.iter().filter(|h| h.target == j).count())
    };
    let [near, far] = struck(1.1);
    assert!(near + far == 2, "{near} {far}");
    assert_eq!(struck(3.), [2, 2]);
}

const KNIGHT: &str = "enemy_1513_dekght";
const ARCHER: &str = "enemy_1513_dekght_2";

fn charge(gone: f64, flying: bool) -> (f64, Vec<usize>) {
    let (mut b, e) = duel(&[(9, 9), (9, 10)], &[(KNIGHT, (9., 9.))], |_| {});
    b.actor_mut(1).set_flying_ally(flying);
    let atk = b.actors()[e[0]].attack();
    until(&mut b, gone.min(35.));
    if gone < 35. {
        b.knock_out(0);
        until(&mut b, gone + 3.);
    }
    let hits = blows(&b, |h| h.source == Some(e[0]) && !h.attack && h.amount > 2.9 * atk);
    (hits.first().map_or(0., |h| h.time), hits.iter().map(|h| h.target).collect())
}

// The splash requires the blocker locked at cast start.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_charge_whose_target_is_gone_strikes_nobody() {
    let (at, struck) = charge(f64::INFINITY, false);
    assert_eq!(struck, [0, 1]);
    assert_eq!(charge(at - 1., false).1, Vec::<usize>::new());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_charge_splashes_on_the_ground_only() {
    assert_eq!(charge(f64::INFINITY, true).1, [0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_knight_rages_at_the_death_of_the_other_kind_only() {
    for (own, other) in [(KNIGHT, ARCHER), (ARCHER, KNIGHT)] {
        for (dead, rages) in [(own, false), (other, true)] {
            let (mut b, e) = duel(&[(11, 9)], &[(own, (9., 9.)), (dead, (6., 9.))], |_| {});
            kill(&mut b, e[1]);
            step(&mut b);
            assert_eq!(has(&b, e[0], "ab:rage"), rages, "{own} at the death of {dead}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_heavy_sailor_drowns_by_a_whole_blow_every_second() {
    let (mut b, _) = duel_on(&[(11, 9)], &[("enemy_1160_hvyslr", (9., 9.))], |_| {}, |data| {
        for cell in data["cells"].as_array_mut().unwrap() {
            *cell = json!(cell.as_u64().unwrap() | 8);
        }
    });
    let at = b.time() + 3.5;
    until(&mut b, at);
    let hits = blows(&b, |h| h.tags.contains(&"drown"));
    assert!(hits.len() >= 3, "{hits:?}");
    assert!(hits.iter().all(|h| h.amount == 1000. && h.source.is_none() && h.no_sp && h.kind == AttackType::None));
    for pair in hits.windows(2) {
        assert!((pair[1].time - pair[0].time - 1.).abs() < 0.01, "{hits:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_nest_pulse_gives_no_sp() {
    let (mut b, e) = duel(&[(9, 9)], &[("enemy_1234_dsubrl", (9., 9.))], |_| {});
    let at = b.time() + 3.;
    until(&mut b, at);
    let hits = blows(&b, |h| h.source == Some(e[0]) && h.tags.contains(&"nestPulse"));
    assert!(hits.len() >= 2 && hits.iter().all(|h| h.no_sp), "{hits:?}");
}

const THROWER: &str = "enemy_1361_dthrow";

fn shells(b: &mut Battle, thrower: usize) -> Vec<(f64, f64)> {
    let mut seen = Vec::new();
    b.edit_projectiles(|p| {
        if p.source == Some(thrower) {
            seen.push((p.x, p.y));
        }
        true
    });
    seen
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fuse_uses_original_power_without_a_dead_source() {
    let (mut b, e) = duel(&[(9, 8)], &[(THROWER, (9.5, 9.))], away_from_crate);
    let i = e[0];
    for _ in 0..300 {
        step(&mut b);
        if !shells(&mut b, i).is_empty() { break; }
    }
    assert!(!shells(&mut b, i).is_empty());
    let atk = b.actors()[i].attack();
    #[derive(Debug)]
    struct Shell;
    b.hooks_mut().on_damage_hit.on(0, false, move |b, _, d| {
        if d.tags.contains(&"shell") {
            assert_eq!((d.source, d.credit, d.killer, d.amount), (None, Some(i), None, atk));
            b.content_mut().insert(Shell);
        }
    });
    b.knock_out(i);
    for _ in 0..160 {
        step(&mut b);
        if b.content().get::<Shell>().is_some() { return; }
    }
    panic!("no blast");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_thrown_shell_flies_at_eight_tiles_a_second() {
    let (mut b, e) = duel(&[(9, 8)], &[(THROWER, (9.5, 9.))], |_| {});
    let mut last: Option<(f64, f64)> = None;
    for _ in 0..300 {
        step(&mut b);
        let now = shells(&mut b, e[0]).first().copied();
        if let (Some(p), Some(q)) = (last, now) {
            assert!(((p.0 - q.0).hypot(p.1 - q.1) - 8. / 30.).abs() < 1e-6, "{p:?} {q:?}");
            return;
        }
        last = now;
    }
    panic!("no shell in flight");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_landed_shell_can_still_be_removed_before_it_goes_off() {
    for removed in [false, true] {
        let (mut b, e) = duel(&[(9, 8)], &[(THROWER, (9.5, 9.))], away_from_crate);
        for _ in 0..300 {
            if !shells(&mut b, e[0]).is_empty() {
                break;
            }
            step(&mut b);
        }
        let thrown = b.time();
        until(&mut b, thrown + 1.5);
        assert_eq!(shells(&mut b, e[0]).len(), 1);
        if removed {
            b.edit_projectiles(|_| false);
        }
        until(&mut b, thrown + 4.6);
        let hits = blows(&b, |h| h.tags.contains(&"shell"));
        assert_eq!(hits.len(), usize::from(!removed), "{hits:?}");
        assert!(hits.iter().all(|h| (h.time - thrown - 4.2).abs() < 0.15), "{thrown} {hits:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_echo_changes_form_by_blows_that_give_no_sp_but_does_not_charge() {
    for no_sp in [false, true] {
        let (mut b, e) = duel(&[(9, 9)], &[("enemy_9023_acdums", (9., 9.))], |_| {});
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e6}));
        tank.persist = true;
        b.actor_mut(e[0]).put(tank);
        for _ in 0..12 {
            let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
            hit.no_sp = no_sp;
            b.deal_damage(e[0], hit);
        }
        assert_eq!(b.actors()[e[0]].enemy_mode(), 1);
        let atk = b.actors()[e[0]].attack();
        let at = b.time() + 1.1;
        until(&mut b, at);
        let played = blows(&b, |h| h.source == Some(e[0]) && !h.attack && h.amount >= atk - 1e-6);
        assert_eq!(played.len(), usize::from(!no_sp), "{played:?}");
    }
}

const YOKAI: &str = "enemy_1005_yokai";

fn run(b: &mut Battle, seconds: f64) {
    let at = b.time() + seconds;
    until(b, at);
}

fn mark(b: &mut Battle, i: usize, key: &str, mods: Value, flags: Value) {
    let mut buff = Buff::new(key, mods);
    buff.persist = true;
    buff.flags = flags;
    b.actor_mut(i).put(buff);
}

const PRIEST: &str = "enemy_2050_smsha";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_priests_gift_starts_at_the_most_hated_and_hurts_a_little() {
    let (mut b, e) = duel(&[(11, 1)], &[(PRIEST, (9., 9.)), (SLIME, (10., 9.)), (SLIME, (9., 11.))], |_| {});
    mark(&mut b, e[2], "test:taunt", json!({"taunt": 1}), Value::Null);
    let atk = b.actors()[e[0]].attack();
    run(&mut b, 18.);
    let gift = blows(&b, |h| h.source == Some(e[0]) && !h.attack);
    assert!(has(&b, e[2], "ab:chainBuff"));
    assert_eq!(gift.first().map(|h| h.target), Some(e[2]), "{gift:?}");
    assert!((gift[0].amount - 0.1 * atk).abs() < 1e-6, "{gift:?} of {atk}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_priests_attack_jumps_to_the_nearest_operator() {
    let (mut b, e) = duel(&[(9, 9), (10, 8), (9, 8)], &[(PRIEST, (9.2, 9.))], away_from_crate);
    wait(&mut b, 12., |b| !blows(b, |h| h.source == Some(e[0]) && h.attack).is_empty());
    let jumps = blows(&b, |h| h.source == Some(e[0]) && !h.attack);
    assert_eq!(jumps.iter().map(|h| h.target).collect::<Vec<_>>(), [2, 1], "{jumps:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_masked_one_turns_by_columns() {
    let (mut b, e) = duel(&[(9, 8), (10, 8), (9, 5)], &[("enemy_2085_skzjxd", (7.7, 9.))], |_| {});
    run(&mut b, 2.);
    let mut loss = |from| {
        let hp = b.actors()[e[0]].hp();
        b.deal_damage(e[0], crate::support::ordinary_damage(from, DamageType::Arts, 1000.));
        hp - b.actors()[e[0]].hp()
    };
    assert!(loss(Some(2)) < 0.9 * loss(None));
}

const MIASMA: &str = "enemy_9006_actoxi";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_miasma_strikes_in_physical() {
    let (b, e) = duel(&[(9, 9)], &[(MIASMA, (9., 9.))], |_| {});
    assert_eq!(b.actors()[e[0]].enemy_definition().unwrap().dmg_type, DamageType::Phys);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_poison_stays_on_those_under_the_cloud_as_it_lands() {
    let (mut b, e) =
        duel(&[(9, 9), (9, 10), (9, 13)], &[(MIASMA, (9., 9.)), (SLIME, (5., 9.))], |_| {});
    kill(&mut b, e[0]);
    run(&mut b, 1.5);
    b.actor_mut(1).set_position((16., 9.));
    b.actor_mut(2).set_position((10., 9.));
    run(&mut b, 12.);
    let hits = blows(&b, |h| h.tags.contains(&"poison"));
    let count = [0, 1, 2].map(|j| hits.iter().filter(|h| h.target == j).count());
    assert_eq!(count, [9, 9, 0], "{hits:?}");
}

const PARASITE: &str = "enemy_9007_acelem";

fn settles(stun: Option<f64>) -> f64 {
    let (mut b, e) = duel(&[(9, 9)], &[(PARASITE, (12., 9.))], |_| {});
    run(&mut b, 2.);
    b.actor_mut(e[0]).set_position((9.3, 9.));
    let blocked = wait(&mut b, 2., |b| b.actors()[e[0]].blocker().is_some());
    if let Some(after) = stun {
        run(&mut b, after);
        b.status(0, e[0], Status::Stun, 1.);
    }
    wait(&mut b, 5., |b| has(b, 0, "ab:parasite")) - blocked
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_parasite_takes_its_clip_to_settle() {
    let after = settles(None);
    assert!((after - 1.2).abs() < 0.1, "{after}");
    let after = settles(Some(0.6));
    assert!((after - 2.8).abs() < 0.15, "{after}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_parasite_is_hated_like_any_other() {
    let (b, e) = duel(&[(9, 9)], &[(PARASITE, (9., 9.))], |_| {});
    assert_eq!(b.actors()[e[0]].enemy_target_priority().0, 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_black_cloud_grabs_the_three_nearest_the_exit() {
    let flyers = [(10.5, 9.), (10.2, 9.), (11., 9.), (8., 9.)];
    let mut field = vec![("enemy_9009_acfort", (10., 9.))];
    field.extend(flyers.map(|at| (YOKAI, at)));
    let (mut b, e) = duel(&[(11, 1)], &field, |spec| spec["routes"][0]["motion"] = json!("FLY"));
    let mut order: Vec<usize> = e[1..].to_vec();
    order.sort_by(|&i, &j| b.remaining(i).total_cmp(&b.remaining(j)));
    wait(&mut b, 30., |b| e[1..].iter().any(|&j| has(b, j, "ab:devoured")));
    let taken: Vec<usize> = order.iter().copied().filter(|&j| has(&b, j, "ab:devoured")).collect();
    assert_eq!(taken, order[..3], "{:?}", order.iter().map(|&j| b.actors()[j].position()).collect::<Vec<_>>());
}

const THORN: &str = "enemy_9040_accrit";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_first_strike_counts_afresh_for_a_redeployed_operator() {
    let (mut b, e) = duel(&[(9, 9)], &[(THORN, (9.3, 9.))], |_| {});
    let provoke = |b: &mut Battle| mark(b, 0, "test:taunt", json!({"taunt": 1}), Value::Null);
    provoke(&mut b);
    let struck = |b: &Battle, n| blows(b, |h| h.source == Some(e[0]) && h.target == 0 && h.attack).len() == n;
    wait(&mut b, 10., |b| struck(b, 1));
    assert!(has(&b, 0, "reg:crit"));
    b.knock_out(0);
    assert!(b.redeploy_home(0, RedeployCost::Free));
    mark(&mut b, 0, "test:tank", json!({"hpFlat": 1e9, "atkMul": 0}), Value::Null);
    provoke(&mut b);
    assert!(!has(&b, 0, "reg:crit"));
    wait(&mut b, 10., |b| struck(b, 2));
    assert!(has(&b, 0, "reg:crit"));
    run(&mut b, 5.1);
    assert!(!has(&b, 0, "reg:crit"), "only the first strike");
}

fn reached(key: &str, buff: &str) -> [bool; 4] {
    [json!({}), json!({"untargetable": true}), json!({"stealth": true}), json!({"invulnerable": true})].map(|flags| {
        let (mut b, e) = duel(&[(9, 9)], &[(key, (17., 9.))], |_| {});
        run(&mut b, 0.1);
        mark(&mut b, 0, "test:state", Value::Null, flags);
        b.actor_mut(e[0]).set_position((9., 10.));
        run(&mut b, 0.5);
        has(&b, 0, buff)
    })
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_shade_reaches_the_unselectable() {
    assert_eq!(reached("enemy_9034_acblk", "reg:blockdown"), [true, true, true, true]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_frost_passes_over_the_unselectable() {
    assert_eq!(reached("enemy_1042_frostd", "ab:frost"), [true, false, false, false]);
}

const TOMB: &str = "enemy_2008_flking";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_tombstone_finishes_the_attack_it_began() {
    let strike = |block_at: f64| {
        let (mut b, e) = duel(&[(9, 9), (9, 10)], &[(TOMB, (9.4, 9.))], away_from_crate);
        mark(&mut b, e[0], "test:free", Value::Null, json!({"unblockable": true}));
        let start = b.time();
        while blows(&b, |h| h.source == Some(e[0]) && h.attack).is_empty() {
            if b.time() >= block_at {
                b.actor_mut(e[0]).remove("test:free");
            }
            assert!(b.time() < start + 20.);
            step(&mut b);
        }
        let hit = blows(&b, |h| h.source == Some(e[0]) && h.attack).remove(0);
        let splashed = !blows(&b, |h| h.tags.contains(&"splash")).is_empty();
        (hit.time, hit.amount, splashed, b.actors()[e[0]].blocker().is_some())
    };
    let free = strike(f64::INFINITY);
    let caught = strike(free.0 - 0.5);
    assert!(free.2 && !free.3 && caught.3, "{free:?} {caught:?}");
    assert_eq!((free.0, free.1, free.2), (caught.0, caught.1, caught.2));
}

const SEEDLING: &str = "enemy_1269_nhfly";

fn throws_itself(stun: Option<f64>) -> (f64, Vec<Blow>) {
    let (mut b, e) = duel(&[(9, 8), (9, 10)], &[(SLIME, (5., 9.)), (SEEDLING, (8.6, 9.))], |_| {});
    let (e, from) = (e[1], b.time());
    if let Some(at) = stun {
        until(&mut b, from + at);
        assert!(b.actors()[e].is_alive() && b.status(0, e, Status::Stun, 1.));
    }
    let dies = wait(&mut b, 5., |b| !b.actors()[e].is_alive());
    assert!(blows(&b, |h| h.target < 2).is_empty(), "the shot is still on its way");
    until(&mut b, dies + 1.);
    (dies - from, blows(&b, |h| h.target < 2))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seedling_dies_as_its_shot_leaves_for_the_most_hated() {
    let (dies, hits) = throws_itself(None);
    assert!((0.3..0.55).contains(&dies), "{dies}");
    assert_eq!(hits.iter().map(|h| h.target).collect::<Vec<_>>(), [1], "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seedling_stunned_out_of_its_attack_lives_to_begin_again() {
    let (dies, hits) = throws_itself(Some(0.2));
    assert!((1.4..1.8).contains(&dies), "{dies}");
    assert_eq!(hits.len(), 1, "{hits:?}");
}

const CATAPULT: &str = "enemy_10162_mnctpt";

/// The blows of a catapult's first volley at three tiles, counted from its first stone, `stun`ned at that time after it.
fn stones(stun: Option<f64>) -> Vec<f64> {
    let (mut b, e) = duel(&[(9, 8)], &[(CATAPULT, (5., 9.))], |_| {});
    let hold = b.time() + 15.;
    while shells(&mut b, e[0]).is_empty() && blows(&b, |h| h.source == Some(e[0])).is_empty() {
        assert!(b.time() < hold, "no stone");
        step(&mut b);
    }
    let thrown = b.time();
    if let Some(at) = stun {
        until(&mut b, thrown + at);
        b.status(0, e[0], Status::Stun, 0.1);
    }
    until(&mut b, thrown + 2.);
    blows(&b, |h| h.source == Some(e[0])).iter().map(|h| h.time - thrown).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_catapults_stones_strike_where_they_land() {
    let found = stones(None);
    assert_eq!(found.len(), 3, "{found:?}");
    for (k, at) in found.iter().enumerate() {
        assert!((at - 0.375 - 0.3 * k as f64).abs() < 0.07, "{found:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stunned_catapult_throws_no_more_of_its_volley() {
    let found = stones(Some(0.1));
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_raider_stunned_out_of_its_aim_hides_again_three_seconds_later() {
    let (mut b, e) = duel(&[(9, 3)], &[("enemy_1404_msnip", (9., 9.))], |_| {});
    let e = e[0];
    let hides = |b: &Battle| b.actors()[e].stealth_active();
    wait(&mut b, 20., |b| has(b, e, "ab:aim"));
    assert!(!hides(&b));
    let cut = b.time() + 0.5;
    until(&mut b, cut);
    b.status(0, e, Status::Stun, 0.3);
    until(&mut b, cut + 0.4);
    assert!(!has(&b, e, "ab:aim"));
    let back = wait(&mut b, 6., hides) - cut;
    assert!((back - 3.).abs() < 0.1, "{back}");
}

const CAMEL: &str = "enemy_10159_mntrjn";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_camel_leaves_the_stunned_until_they_come_to() {
    let (mut b, e) = duel(&[(5, 5)], &[(SLIME, (9., 9.)), (SLIME, (9., 9.)), (CAMEL, (9., 9.))], |_| {});
    b.status(0, e[0], Status::Stun, 1.);
    let at = b.time() + 0.5;
    until(&mut b, at);
    assert_eq!([0, 1].map(|k| b.actors()[e[k]].is_hidden()), [false, true]);
    until(&mut b, at + 1.);
    assert!(b.actors()[e[0]].is_hidden());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_camel_loads_those_nearest_the_exit_first() {
    for flip in [false, true] {
        let mut units: Vec<_> = (0..6)
            .map(|k| (SLIME, (8.6 + 0.15 * f64::from(if flip { 5 - k } else { k }), 9.)))
            .collect();
        units.push((CAMEL, (9., 9.)));
        let (mut b, e) = duel(&[(5, 5)], &units, |_| {});
        let last = (0..6).min_by(|&p, &q| b.enemy_hatred(e[p]).total_cmp(&b.enemy_hatred(e[q]))).unwrap();
        step(&mut b);
        step(&mut b);
        let left: Vec<_> = (0..6).filter(|&k| !b.actors()[e[k]].is_hidden()).collect();
        assert_eq!(left, [last], "{flip}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn polluted_ground_gives_no_sp() {
    let (mut b, e) = duel(&[(9, 9)], &[("enemy_1267_nhpbr", (9., 9.)), (SLIME, (5., 9.))], |_| {});
    kill(&mut b, e[0]);
    let at = b.time() + 3.;
    until(&mut b, at);
    let hits = blows(&b, |h| h.tags.contains(&"pollution"));
    assert!(!hits.is_empty() && hits.iter().all(|h| h.no_sp), "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_ugly_thing_bursts_under_a_flying_operator() {
    let (mut b, e) = duel(&[(9, 9), (9, 10)], &[("enemy_1512_mcmstr", (10., 9.))], |_| {});
    b.actor_mut(1).set_flying_ally(true);
    b.lose_hp(e[0], 1e9, Some(0), &[]);
    let from = b.time();
    run(&mut b, 2.3);
    let burst = blows(&b, |h| h.source == Some(e[0]) && !h.attack && h.time > from + 2.);
    assert_eq!(burst.iter().map(|h| h.target).collect::<Vec<_>>(), [0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_regulator_spends_its_charge_as_its_attack_ends() {
    const REGULATOR: &str = "enemy_1375_ltnclr";
    let charged = |b: &Battle, i: usize| b.actors()[i].buffs().iter().find(|v| v.key == "reg:boost").map_or(0., |v| v.mods()["atkFinal"].as_f64().unwrap());
    let start = || {
        let (mut b, e) = duel(&[(9, 9)], &[(REGULATOR, (3., 9.))], |_| {});
        run(&mut b, 6.);
        b.actor_mut(e[0]).set_position((9.4, 9.));
        wait(&mut b, 5., |b| b.actors()[e[0]].in_attack_state(b.time()));
        (b, e[0])
    };
    let (mut b, i) = start();
    let full = charged(&b, i);
    assert!(full >= 200., "{full}");
    wait(&mut b, 5., |b| !blows(b, |h| h.source == Some(i) && h.time > 6.).is_empty());
    run(&mut b, 0.2);
    assert!(charged(&b, i) >= full);
    wait(&mut b, 5., |b| !b.actors()[i].in_attack_state(b.time()));
    run(&mut b, 0.1);
    assert_eq!(charged(&b, i), 0.);

    let (mut b, i) = start();
    assert!(b.status(0, i, Status::Stun, 0.5));
    run(&mut b, 0.2);
    assert!(blows(&b, |h| h.source == Some(i) && h.time > 6.).is_empty());
    assert_eq!(charged(&b, i), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn diver_samples_water_every_fifth_of_a_second() {
    let (mut b, e) = duel_on(&[(11, 9)], &[("enemy_1158_divman", (9., 9.))], |_| {}, |data| {
        for cell in data["cells"].as_array_mut().unwrap() {
            *cell = json!(cell.as_u64().unwrap() | 8);
        }
    });
    until(&mut b, 0.2 - 1. / 30.);
    assert!(!has(&b, e[0], "ab:swim"));
    step(&mut b);
    assert!(has(&b, e[0], "ab:swim"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vine_power_advances_in_tenths_before_the_first_attack() {
    let (mut b, e) = duel(&[(9, 3)], &[("enemy_10067_ftsjc", (9., 9.))], |_| {});
    let base = b.actors()[e[0]].attack();
    for n in 1..=4 {
        let at = n as f64 / 10.;
        until(&mut b, at - 1. / 30.);
        let before = b.actors()[e[0]].attack() / base;
        assert!((before - (1. + 2. * (at - 0.1) / 50.)).abs() < 1e-6);
        step(&mut b);
        let actual = b.actors()[e[0]].attack() / base;
        assert!((actual - (1. + 2. * at / 50.)).abs() < 1e-6, "{at} {actual}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rush_listener_creates_the_child_at_its_own_first_beat() {
    for (key, at) in [("enemy_1072_dlancer", 0.5), ("enemy_1413_mmstck", 0.6)] {
        let (mut b, e) = duel(&[(9, 3)], &[(key, (8., 9.))], |s| {
            s["routes"][0]["start"] = json!([9, 8]);
        });
        let first = wait(&mut b, 2., |b| has(b, e[0], "ab:rush"));
        assert!((first - at).abs() < 1e-6, "{key} {first}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn boar_child_beats_are_not_quantized_to_the_listener() {
    let (mut b, e) = duel(&[(9, 3)], &[("enemy_1309_mhboar_2", (8., 9.))], |s| {
        s["routes"][0]["start"] = json!([9, 8]);
    });
    until(&mut b, 3.3);
    assert!(!has(&b, e[0], "reg:boarRush"));
    step(&mut b);
    assert!(has(&b, e[0], "reg:boarRush"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pollution_waits_a_full_interval_for_each_late_arrival() {
    let (mut b, e) = duel(&[(9, 3)], &[("enemy_1267_nhpbr", (9., 9.)), (SLIME, (5., 9.))], |_| {});
    kill(&mut b, e[0]);
    let start = b.time();
    let hits = |b: &Battle| blows(b, |h| h.tags.contains(&"pollution") && h.target == 0).len();
    until(&mut b, start + 0.5);
    b.actor_mut(0).set_position((9., 9.));
    until(&mut b, start + 1.4);
    assert_eq!(hits(&b), 0);
    until(&mut b, start + 1.6);
    assert_eq!(hits(&b), 1);
    b.actor_mut(0).set_position((3., 9.));
    until(&mut b, start + 2.7);
    assert_eq!(hits(&b), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pollution_does_not_detach_on_an_exit_during_hit_lock() {
    let (mut b, e) = duel(&[(9, 9)], &[("enemy_1267_nhpbr", (9., 9.)), (SLIME, (5., 9.))], |_| {});
    kill(&mut b, e[0]);
    let start = b.time();
    until(&mut b, start + 0.5);
    b.actor_mut(0).set_position((3., 9.));
    until(&mut b, start + 2.2);
    assert_eq!(blows(&b, |h| h.tags.contains(&"pollution") && h.target == 0).len(), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unbalance_creates_a_bleed_timer_only_on_the_listener_beat() {
    use simcore_engine::engine::PushDirection;
    for key in ["enemy_1191_krgrg", "enemy_1328_cbjedi"] {
        let (mut b, e) = duel(&[(9, 3)], &[(key, (8., 9.))], |s| {
            s["routes"][0]["start"] = json!([9, 8]);
        });
        let i = e[0];
        until(&mut b, 1.);
        let force = b.actors()[i].mass() + 2.;
        assert!(b.push_enemy(0, i, force, PushDirection::Away, false));
        let ticks = |b: &Battle| blows(b, |h| h.target == i && h.tags.contains(&"periodic")).len();
        for _ in 0..3 { step(&mut b); }
        assert_eq!(ticks(&b), 0, "{key}");
        step(&mut b);
        assert_eq!(ticks(&b), 1, "{key}");
    }
}
