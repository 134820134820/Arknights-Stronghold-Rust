// Enemy skills: when they are picked, how their cooldowns run and when they strike.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::{DamageType, DeathReason, Status};

/// A damage event from the enemy: time, target, and whether it was an ordinary attack.
#[derive(Clone, Copy, Debug)]
struct Hit {
    time: f64,
    target: usize,
    attack: bool,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

#[derive(Debug)]
struct Watched(&'static str);

/// Operators (tanks that deal no damage) stand on the given (row, col) tiles in deployment order. One `key` spawns
/// and is pinned at row 9, col 9 for `seconds`. Returns the enemy's damage events and the share of the pinned
/// steps in which it was blocked.
fn run(pack: &Pack, key: &'static str, tiles: &[(i64, i64)], seconds: f64) -> (Vec<Hit>, f64) {
    run_stunned(pack, key, tiles, seconds, None)
}

/// `run`, stunning the enemy at `stun.0` for `stun.1` seconds.
fn run_stunned(
    pack: &Pack,
    key: &'static str,
    tiles: &[(i64, i64)],
    seconds: f64,
    stun: Option<(f64, f64)>,
) -> (Vec<Hit>, f64) {
    let pokes: Vec<_> = stun
        .map(|(at, span)| (at, Poke::Status(Status::Stun, span)))
        .into_iter()
        .collect();
    let (hits, blocked, _) = run_traced(pack, key, tiles, seconds, &pokes);
    (hits, blocked)
}

/// Something done to the enemy during a run.
#[derive(Clone, Copy)]
enum Poke {
    /// A status for the given seconds.
    Status(Status, f64),
    /// True damage of the given share of its maximum HP.
    Hurt(f64),
    /// Healing of the given share of its maximum HP.
    Heal(f64),
    /// Stacks of palsy.
    Palsy(usize),
    Slow(f64),
    /// Apply a status to the operator at the given index for the given duration.
    Ally(usize, Status, f64),
    /// Damage of the given type and amount, from no source.
    Strike(DamageType, f64),
}

/// `run`, doing each `pokes` entry's `.1` to the enemy at its `.0`, and also returning each time a buff key appeared
/// on it or (as `-key`) left it.
fn run_traced(
    pack: &Pack,
    key: &'static str,
    tiles: &[(i64, i64)],
    seconds: f64,
    pokes: &[(f64, Poke)],
) -> (Vec<Hit>, f64, Vec<(f64, String)>) {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = tiles
        .iter()
        .enumerate()
        .map(|(i, &(row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row,
                "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({key: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.content_mut().insert(Watched(key));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            let key = b.content().get::<Watched>().unwrap().0;
            if d.source.is_some_and(|s| b.actors()[s].key() == key) {
                let hit = Hit {
                    time: b.time(),
                    target,
                    attack: d.is_attack(),
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    let mut pinned: Option<usize> = None;
    let (mut steps, mut blocked) = (0, 0);
    let mut buffs: Vec<(f64, String)> = Vec::new();
    let mut on: Vec<String> = Vec::new();
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        if let Some(i) = pinned {
            let now: Vec<String> = b.actors()[i]
                .buffs()
                .iter()
                .map(|buff| buff.key.to_string())
                .collect();
            for k in now.iter().filter(|k| !on.contains(k)) {
                buffs.push((b.time(), k.clone()));
            }
            for k in on.iter().filter(|k| !now.contains(k)) {
                buffs.push((b.time(), format!("-{k}")));
            }
            on = now;
            let now = b.time();
            for &(_, poke) in pokes.iter().filter(|(at, _)| (now - at).abs() < 0.5 / 30.) {
                match poke {
                    Poke::Status(status, span) => {
                        b.status(0, i, status, span);
                    }
                    Poke::Hurt(share) => {
                        let amount = b.actors()[i].max_hp() * share;
                        let mut hit = crate::support::ordinary_damage(None, DamageType::True, amount);
                        hit.ignore_select = true;
                        b.deal_damage(i, hit);
                    }
                    Poke::Heal(share) => {
                        let amount = b.actors()[i].max_hp() * share;
                        b.heal(i, i, amount, false);
                    }
                    Poke::Palsy(stacks) => b.apply_palsy(Some(0), i, stacks),
                    Poke::Slow(pct) => {
                        b.apply_strongest(
                            i,
                            "slowdown",
                            1e9,
                            -pct,
                            json!({"movePct": pct, "aspdPct": pct}),
                            None,
                        );
                    }
                    Poke::Ally(..) => unimplemented!(),
                    Poke::Strike(kind, amount) => {
                        let mut hit = crate::support::ordinary_damage(None, kind, amount);
                        hit.ignore_select = true;
                        b.deal_damage(i, hit);
                    }
                }
            }
            steps += 1;
            blocked += usize::from(b.actors()[i].blocker().is_some());
            continue;
        }
        if let Some(i) =
            (0..b.actors().len()).find(|&i| b.actors()[i].key() == key && b.actors()[i].is_alive())
        {
            b.actor_mut(i).set_position((9., 9.));
            let mut hold = Buff::new("test:hold", Value::Null);
            hold.persist = true;
            hold.flags = json!({"noMove": true});
            b.actor_mut(i).put(hold);
            pinned = Some(i);
        }
    }
    assert!(pinned.is_some(), "the {key} never spawned");
    let hits = b
        .content()
        .get::<Hits>()
        .map_or_else(Vec::new, |hits| hits.0.clone());
    (hits, blocked as f64 / steps.max(1) as f64, buffs)
}

const UAREAP: &str = "enemy_10123_uareap";
const VTSK: &str = "enemy_10027_vtsk";

// The vtsk picks MultiCombat only while blocked. Shooting an ally in its range (radius 1.5) from an
// unblocked spot never brings the extra hits; on its blocker it does.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vtsk_multi_combat_only_on_its_blocker() {
    let pack = support::pack();
    // Past the entrance barrage (Appear, striking until 6.4 s) and the MultiCombat initCooldown 10.
    let extra = |hits: &[Hit]| hits.iter().filter(|h| !h.attack && h.time > 7.).count();
    // The stage's crate at (10, 9) blocks it for its first seconds, through Appear, until it breaks the crate.
    let (hits, blocked) = run(pack, VTSK, &[(10, 10)], 40.);
    assert!(
        blocked < 0.25 && hits.iter().any(|h| h.attack && h.target == 0),
        "{blocked} {hits:?}"
    );
    assert_eq!(extra(&hits), 0, "{hits:?}");
    let (hits, blocked) = run(pack, VTSK, &[(9, 9)], 40.);
    assert!(blocked > 0.99, "{blocked}");
    assert!(extra(&hits) >= 2, "{hits:?}");
}

// MultiCombat's clip lasts 4.966667 s, within the 5 s attack interval, so it plays at full length. The
// cooldown holds through the cast and restarts at its end: it comes back every 15 + 4.966667 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vtsk_multi_combat_cooldown_counts_from_its_cast_end() {
    let pack = support::pack();
    let (hits, blocked) = run(pack, VTSK, &[(9, 9)], 60.);
    assert!(blocked > 0.99, "{blocked}");
    // The hits of one MultiCombat come within a second of each other.
    let casts: Vec<f64> = hits
        .iter()
        .filter(|h| !h.attack && h.time > 7.)
        .map(|h| h.time)
        .fold(Vec::new(), |mut casts, t| {
            if casts.last().is_none_or(|&last| t - last > 1.) {
                casts.push(t);
            }
            casts
        });
    assert!(casts.len() >= 2, "{hits:?}");
    for pair in casts.windows(2) {
        assert!(pair[1] - pair[0] >= 15. + 149. / 30. - 1e-6, "{casts:?}");
    }
}

// Each volley is three missiles 0.2 s apart within a radius of 1.7. A missile prefers a target not yet
// picked, but with none left picks the same one again: a lone ally 1.41 tiles away takes all three.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn uareap_fires_three_missiles_within_its_range() {
    let pack = support::pack();
    let (hits, _) = run(pack, UAREAP, &[(10, 10)], 18.);
    let missiles: Vec<f64> = hits.iter().filter(|h| !h.attack).map(|h| h.time).collect();
    assert!(missiles.len() >= 3, "{hits:?}");
    let first = &missiles[..3];
    assert!(
        (first[1] - first[0] - 0.2).abs() < 0.04 && (first[2] - first[1] - 0.2).abs() < 0.04,
        "{missiles:?}"
    );
    assert!(
        missiles.get(3).is_none_or(|&t| t - first[2] > 5.),
        "{missiles:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn uareap_missiles_do_not_favour_its_blocker() {
    #[derive(Debug, Default)]
    struct Missiles(Vec<usize>);
    let mut b = m04(support::pack(), UAREAP, None, &[(10, 4), (11, 5)]);
    for i in 0..2 {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0, "blockCnt": 3 * (1 - i)}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    b.hooks_mut().on_damage_taken.on(0, false, |b: &mut Battle, target, d, _| {
        if d.is_skill && !b.actors()[target].is_enemy() {
            b.content_mut().get_or_default::<Missiles>().0.push(target);
        }
    });
    while b.time() < 1. {
        support::step(&mut b).unwrap();
    }
    let i = b.actors().iter().position(|a| a.key() == UAREAP).unwrap();
    b.actor_mut(i).set_position((4.4, 10.));
    while b.time() < 12. {
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.actors()[i].blocker(), Some(0));
    assert_eq!(b.content().get::<Missiles>().unwrap().0[..3], [1, 0, 1]);
}

/// The raw damage and time of the missiles of one siege unit walking past an operator, its attack doubled at `boost`.
fn missile_damage(boost: f64) -> Vec<(f64, f64)> {
    #[derive(Debug, Default)]
    struct Missiles(Vec<(f64, f64)>);
    let mut b = m04_lone(support::pack(), UAREAP, None);
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    b.hooks_mut().on_damage_hit.on(-1000, false, |b: &mut Battle, target, d| {
        if target == 0 && d.is_skill {
            let at = b.time();
            b.content_mut().get_or_default::<Missiles>().0.push((at, d.amount));
        }
    });
    let mut boosted = false;
    while b.time() < 20. {
        support::step(&mut b).unwrap();
        if b.time() >= boost && !boosted {
            boosted = true;
            let i = b.actors().iter().position(|a| a.key() == UAREAP).unwrap();
            let mut buff = Buff::new("test:boost", json!({"atkMul": 2}));
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
    }
    std::mem::take(&mut b.content_mut().get_or_default::<Missiles>().0)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn uareap_missiles_strike_with_the_attack_of_the_moment() {
    let plain = missile_damage(f64::INFINITY);
    let first = plain[0];
    let boosted = missile_damage(first.0 - 0.3);
    assert_eq!(boosted[0].0, first.0);
    assert!((boosted[0].1 - 2. * first.1).abs() < 1e-6, "{plain:?} {boosted:?}");
}

const BDGUAD: &str = "enemy_1409_bdguad_2";

// A stun interrupts an enemy's cast, and the 15 s cooldown restarts at the interrupt. Stunned 2.5 s into
// its 3.03 s cast, after both shells, the guard casts again 2.5 + 15 s after the first cast began.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_interrupted_cast_restarts_the_cooldown_at_the_interrupt() {
    let pack = support::pack();
    let skill = |hits: &[Hit]| {
        hits.iter()
            .filter(|h| !h.attack)
            .map(|h| h.time)
            .collect::<Vec<_>>()
    };
    let (hits, _) = run(pack, BDGUAD, &[(9, 1)], 12.);
    let shells = skill(&hits);
    assert!(!shells.is_empty(), "{hits:?}");
    // The first shell leaves 1.867 s into the cast and flies 8 tiles at speed 5.
    let start = shells[0] - 56. / 30. - 8. / 5.;
    let (hits, _) = run_stunned(
        pack,
        BDGUAD,
        &[(9, 1)],
        start + 25.,
        Some((start + 2.5, 0.5)),
    );
    let shells = skill(&hits);
    let next = shells.iter().find(|&&t| t > shells[0] + 1.).copied();
    assert!(
        next.is_some_and(|t| (t - shells[0] - 17.5).abs() < 0.15),
        "{start} {shells:?}"
    );
}

// MultiCombat is its own cast: it strikes the blocker 3.033 s in, then twice more 0.1 s apart.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vtsk_multi_combat_strikes_three_times_a_tenth_apart() {
    let pack = support::pack();
    let (hits, _) = run(pack, VTSK, &[(9, 9)], 40.);
    let strikes: Vec<f64> = hits
        .iter()
        .filter(|h| !h.attack && h.time > 7.)
        .map(|h| h.time)
        .collect();
    assert!(strikes.len() >= 3, "{hits:?}");
    assert!(
        (strikes[1] - strikes[0] - 0.1).abs() < 0.02
            && (strikes[2] - strikes[1] - 0.1).abs() < 0.02,
        "{strikes:?}"
    );
}

// Palsy interrupts an attack 2 s after it starts, and a skill cast in the attack's place too: the
// multi-hit cast begun at 11.4 s under palsy is cut 2 s in, before its first strike at 3.033 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn palsy_leaves_a_skill_cast_in_the_attacks_place_alone() {
    let pack = support::pack();
    let multi = |hits: &[Hit]| {
        hits.iter()
            .filter(|h| !h.attack && h.time > 8.)
            .map(|h| h.time)
            .collect::<Vec<_>>()
    };
    let (hits, _) = run(pack, VTSK, &[(9, 9)], 16.);
    let plain = multi(&hits);
    assert!(
        plain.first().is_some_and(|&t| (t - 14.433).abs() < 0.05),
        "{hits:?}"
    );
    let (hits, _, buffs) = run_traced(pack, VTSK, &[(9, 9)], 16., &[(10.5, Poke::Palsy(1))]);
    assert_eq!(multi(&hits), plain);
    assert!(!buffs.iter().any(|(_, k)| k == "-palsy"), "{buffs:?}");
}

const BOMBD: &str = "enemy_1040_bombd";

// The bomb leaves 0.267 s into a 1 s attack clip. The run starts as soon as that cast ends, finished or
// interrupted, without waiting for the bomb, and there is only one cast. Stunned before the throw, the
// bomber throws nothing, runs at once and never bombs again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bombd_runs_when_its_cast_ends_and_bombs_once() {
    let pack = support::pack();
    // The ally stands 1.41 tiles away, inside the bomber's range.
    let (hits, _, buffs) = run_traced(pack, BOMBD, &[(10, 10)], 20., &[]);
    let run = |buffs: &[(f64, String)]| {
        buffs
            .iter()
            .find(|(_, k)| k == "ab:bombRun")
            .map(|&(t, _)| t)
    };
    let bombs = |hits: &[Hit]| hits.iter().filter(|h| !h.attack).count();
    assert_eq!(bombs(&hits), 1, "{hits:?}");
    let start = run(&buffs).expect("the bomber never ran") - 1.;
    let (hits, _, buffs) = run_traced(
        pack,
        BOMBD,
        &[(10, 10)],
        40.,
        &[(start + 0.1, Poke::Status(Status::Stun, 0.5))],
    );
    assert_eq!(bombs(&hits), 0, "{hits:?}");
    assert!(
        run(&buffs).is_some_and(|t| (t - start - 0.1).abs() < 0.05),
        "{start} {buffs:?}"
    );
}

const DWLOCK: &str = "enemy_1275_dwlock_2";

// While it casts DeathEye the enemy is immune to silence, so silence cannot break the line. The line
// strikes 8 times, every 1 s from the moment it connects, before the burst.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dwlock_2_death_eye_is_not_broken_by_silence() {
    let pack = support::pack();
    // The skill's hits: those not riding on an attack (the attack's apoptosis rider).
    let skill = |hits: &[Hit]| -> Vec<f64> {
        let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
        hits.iter()
            .filter(|h| !h.attack && !attacks.iter().any(|&t| (t - h.time).abs() < 1e-6))
            .map(|h| h.time)
            .collect()
    };
    let (hits, _) = run(pack, DWLOCK, &[(9, 10)], 30.);
    let quiet = skill(&hits);
    assert_eq!(quiet.len(), 9, "{hits:?}");
    let (hits, _, _) = run_traced(
        pack,
        DWLOCK,
        &[(9, 10)],
        30.,
        &[(quiet[0] + 2.5, Poke::Status(Status::Silence, 3.))],
    );
    assert_eq!(skill(&hits), quiet, "{hits:?}");
}

const CNVSAX: &str = "enemy_10034_cnvsax";

// The jazzman throws its lasso one attack interval into the cast. The cooldown buff it gains at the
// throw lasts 10.6 s and ends the cast. The lasso strikes as it connects, here at once on the blocker,
// then every 0.5 s: 22 strikes per cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cnvsax_lasso_strikes_from_the_throw_until_the_cd_buff_ends() {
    let pack = support::pack();
    let (hits, blocked) = run(pack, CNVSAX, &[(9, 9)], 20.);
    assert!(blocked > 0.99, "{blocked}");
    let mut strikes: Vec<f64> = hits.iter().filter(|h| !h.attack).map(|h| h.time).collect();
    strikes.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    assert!(!strikes.is_empty(), "{hits:?}");
    let first: Vec<f64> = strikes
        .iter()
        .copied()
        .filter(|&t| t < strikes[0] + 11.)
        .collect();
    assert_eq!(first.len(), 22, "{strikes:?}");
}

// The lasso's target is picked as it is thrown, one attack interval into the cast. If the blocker it
// began on turns untargetable just before the throw (while still blocking), the lasso goes to the other
// operator in range.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cnvsax_throws_its_lasso_at_the_target_it_began_with() {
    let pack = support::pack();
    let tiles = [(9, 8), (9, 7)];
    let strikes = |hits: &[Hit]| -> Vec<(f64, usize)> {
        hits.iter()
            .filter(|h| !h.attack)
            .map(|h| (h.time, h.target))
            .collect()
    };
    let plain = strikes(&watch(pack, CNVSAX, &tiles, json!({}), 20., |_, _| {}));
    let &(throw, target) = plain.first().expect("no lasso");
    assert_eq!(target, 0, "{plain:?}");
    let fade = throw - 0.1;
    let hits = watch(pack, CNVSAX, &tiles, json!({}), throw + 3., |b, _| {
        if (b.time() - fade).abs() < 0.5 / 30. {
            let mut buff = Buff::new("test:fade", Value::Null);
            buff.flags = json!({"untargetable": true});
            buff.persist = true;
            b.actor_mut(0).put(buff);
        }
    });
    let after = strikes(&hits);
    assert!(after.iter().all(|&(_, j)| j == 0), "{after:?}");
    assert!(after.iter().any(|&(t, _)| (t - throw).abs() < 0.5), "throw {throw}: {after:?}");
}

// Hurt below its threshold while a basic attack winds up, the dsdivi splits at once and that attack never
// strikes.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dsdivi_split_interrupts_the_attack_winding_up() {
    let pack = support::pack();
    let key = "enemy_1436_dsdivi";
    let attacks =
        |hits: &[Hit]| -> Vec<f64> { hits.iter().filter(|h| h.attack).map(|h| h.time).collect() };
    let (plain, _) = run(pack, key, &[(9, 9)], 12.);
    let plain = attacks(&plain);
    let strike = *plain.iter().find(|&&t| t > 3.).expect("no attack");
    let (hits, _, buffs) = run_traced(
        pack,
        key,
        &[(9, 9)],
        strike + 0.5,
        &[(strike - 0.1, Poke::Hurt(0.7))],
    );
    let hurt = attacks(&hits);
    assert!(
        !hurt.iter().any(|&t| (t - strike).abs() < 1e-6),
        "struck at {strike}: {hurt:?} {buffs:?}"
    );
}

// Both shells explode alike. The 1-tile blast also reaches the
// edge of an operator's 0.25-tile collider, whichever tank the shell chose.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dthrow_shell_hits_only_operators_overlapping_its_one_tile_blast() {
    for key in ["enemy_1361_dthrow", "enemy_1361_dthrow_2"] {
        for (gap, expected) in [(1.2, 2), (1.3, 1)] {
            let hits = watch(
                support::pack(),
                key,
                &[(9, 9), (9, 8)],
                json!({}),
                12.,
                |b, _| b.actor_mut(1).set_position((9. - gap, 9.)),
            );
            let first = hits.first().expect("missing shell").time;
            let victims = hits.iter().filter(|h| h.time == first).count();
            assert_eq!(victims, expected, "{key} gap={gap}: {hits:?}");
        }
    }
}

const YMGTOP: &str = "enemy_10116_ymgtop";

// Both radii are 1 in the season data. Separate them to check which override reaches the spin's targets.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ymgtop_spin_uses_the_mode_attack_radius_override() {
    for (key, reaches_second) in [
        ("RotateDamage.attack@range_radius", false),
        ("RotateDamage.attack@ability_range_radius", true),
    ] {
        let hits = watch_overridden(
            support::pack(),
            YMGTOP,
            &[(9, 9), (9, 8)],
            json!({"stats": {"maxHp": 1e7}, "talents": {"bb": {key: 2.}}}),
            14.,
            |b, i| {
                let (x, y) = b.actors()[i].position();
                b.actor_mut(1).set_position((x - 1.6, y));
            },
        );
        assert!(hits.iter().any(|h| !h.attack && h.target == 0), "{hits:?}");
        assert_eq!(
            hits.iter().any(|h| !h.attack && h.target == 1),
            reaches_second,
            "{key}: {hits:?}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ymgtop_spin_deals_one_attack_before_defense() {
    for (atk, def, expected) in [
        (726., 297., 429.),
        (726., 535.6, 190.4),
        (726., 412., 314.),
        (798.6, 376., 422.6),
        (798.6, 535.6, 263.),
    ] {
        let mut installed = false;
        let hits = watch(
            support::pack(),
            YMGTOP,
            &[(9, 9)],
            json!({"atk": atk}),
            15.,
            |b, i| {
                if installed {
                    return;
                }
                installed = true;
                let delta = def - b.actors()[0].defense();
                b.actor_mut(0)
                    .put(Buff::new("test:def", json!({"defFlat":delta})));
                b.hooks_mut()
                    .on_damage_taken
                    .on(0, false, move |_, j, d, amount| {
                        if j == 0 && d.source == Some(i) {
                            assert!(
                                (amount - expected).abs() < 1e-6,
                                "atk={atk} def={def} basic={} dealt={amount}",
                                d.is_attack()
                            );
                        }
                    });
            },
        );
        assert!(hits.iter().any(|h| h.attack), "missing basic attack");
        assert!(hits.iter().any(|h| !h.attack), "missing spin");
    }
}

// The mode switch (first after 10 s, cooldown 60 s) belongs to the default mode: its timer stands still
// through the 60 s spin, so the next spin starts 60 s after the top is back in the default mode.
// (The fixture's battle ends before that.)
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ymgtop_cooldown_stands_still_while_it_spins() {
    let pack = support::pack();
    let (hits, _) = run(pack, YMGTOP, &[(9, 9)], 120.);
    let spins: Vec<f64> = hits.iter().filter(|h| !h.attack).map(|h| h.time).collect();
    let first = *spins.first().expect("the top never spun");
    assert!(spins.iter().any(|&t| t > first + 50.), "{spins:?}");
    let gap: Vec<f64> = spins
        .iter()
        .copied()
        .filter(|&t| t > first + 62. && t < first + 118.)
        .collect();
    assert!(gap.is_empty(), "{gap:?}");
}

const TRSLIM: &str = "enemy_10001_trslim";

// The slime switches to running for good. It has no skills while running, so it does this once, and
// the speed bonus stays.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trslim_runs_once_for_good() {
    let pack = support::pack();
    let (_, _, buffs) = run_traced(pack, TRSLIM, &[(5, 5)], 40., &[(2., Poke::Hurt(0.6))]);
    let runs: Vec<_> = buffs
        .iter()
        .filter(|(_, k)| k.ends_with("ab:run"))
        .collect();
    assert_eq!(runs.len(), 1, "{buffs:?}");
    assert_eq!(runs[0].1, "ab:run", "{buffs:?}");
}

// A silenced enemy cannot use a skill unless that skill ignores silence. MultiCombat does not, so a
// silenced vtsk never strikes its blocker with it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silence_holds_back_a_skill_without_ignore_silence() {
    let pack = support::pack();
    let strikes = |hits: &[Hit]| hits.iter().filter(|h| !h.attack && h.time > 7.).count();
    let (hits, _) = run(pack, VTSK, &[(9, 9)], 40.);
    assert!(strikes(&hits) > 0, "{hits:?}");
    let (hits, _, _) = run_traced(
        pack,
        VTSK,
        &[(9, 9)],
        40.,
        &[(1., Poke::Status(Status::Silence, 60.))],
    );
    assert_eq!(strikes(&hits), 0, "{hits:?}");
}

const CQBW: &str = "enemy_1504_cqbw";

// The C4 of the default mode and of T1 are two skills with their own timers; leaving T1 freezes T1's,
// and a later return resumes it. Hurt to T1 the cqbw bombs at once; healed back and hurt into T1 again
// two seconds later, it does not bomb until T1's 20 s cooldown has run out across both stays.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cqbw_keeps_a_timer_for_each_mode_c4() {
    let pack = support::pack();
    let pokes = [
        (1., Poke::Hurt(0.6)),
        (12., Poke::Heal(0.5)),
        (14., Poke::Hurt(0.6)),
    ];
    let (hits, _, _) = run_traced(pack, CQBW, &[(9, 10)], 30., &pokes);
    let bombs: Vec<f64> = hits.iter().filter(|h| !h.attack).map(|h| h.time).collect();
    assert!(bombs.first().is_some_and(|&t| t < 10.), "{bombs:?}");
    assert!(!bombs.iter().any(|&t| t > 15. && t < 25.), "{bombs:?}");
}

const DEKGHT_2: &str = "enemy_1513_dekght_2";

// The burst skill takes the place of an attack on the frame that attack would start, one interval (4
// s) after the last began. Normal shots land 1.1 s into the attack (1 s wind-up and the flight). The
// skill throws a shell (speed 10) at 1 s; the target it hits goes off 2.5 s later. The cast restarts
// the main attack's interval, so the next shot lands 4 + 1.1 s and a frame after the cast began.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dekght_2_burst_follows_the_shell_it_throws() {
    let pack = support::pack();
    let (hits, _) = run(pack, DEKGHT_2, &[(9, 10)], 40.);
    let burst = hits.iter().find(|h| !h.attack).expect("no burst").time;
    let before = hits
        .iter()
        .filter(|h| h.attack && h.time < burst)
        .last()
        .expect("no attack")
        .time;
    let after = hits
        .iter()
        .find(|h| h.attack && h.time > burst)
        .expect("no attack after")
        .time;
    let cast = before - 1.1 + 4. + 1. / 30.;
    assert!(
        (burst - cast - 3.6).abs() < 0.05,
        "burst {} s into the cast: {hits:?}",
        burst - cast
    );
    assert!(
        (after - cast - 5.1 - 1. / 30.).abs() < 0.05,
        "next shot {} s after the cast: {hits:?}",
        after - cast
    );
}

// The burst hits every unit in the x-5 cross around the line's target, without limit: the operator beside
// that target is hit too.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dwlock_2_burst_hits_the_cross_around_its_target() {
    let pack = support::pack();
    let (hits, _) = run(pack, DWLOCK, &[(9, 10), (10, 10)], 30.);
    let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    let skill: Vec<&Hit> = hits
        .iter()
        .filter(|h| !h.attack && !attacks.iter().any(|&t| (t - h.time).abs() < 1e-6))
        .collect();
    let burst = skill.last().expect("no skill hit").time;
    let at_burst = skill
        .iter()
        .filter(|h| (h.time - burst).abs() < 1e-6)
        .count();
    assert_eq!(at_burst, 2, "{hits:?}");
}

// The volley starts three frames after the skill and lasts 2.233 s; the 10 s cooldown restarts as the
// cast ends, 3/30 + 2.233 + 10 s after it began. The skill then waits for the 3.5 s ranged attack, which
// the cast restarted: the next volley takes the place of the fourth attack after the cast, 14 s on.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn uareap_volley_waits_for_its_ranged_attack() {
    let pack = support::pack();
    let (hits, _) = run(pack, UAREAP, &[(10, 10)], 25.);
    let missiles: Vec<f64> = hits.iter().filter(|h| !h.attack).map(|h| h.time).collect();
    assert!(missiles.len() >= 4, "{hits:?}");
    let gap = missiles[3] - missiles[0];
    assert!(
        (gap - 4. * (3.5 + 1. / 30.)).abs() < 0.05,
        "volleys {gap} s apart: {missiles:?}"
    );
}

/// Runs an enemy on act3autochess_m04's lower gate with tank operators on `tiles`, doing each `pokes`
/// entry's `.1` to it at its `.0`. Returns its position after each step and whether it is palsied then.
fn walk(
    pack: &Pack,
    key: &'static str,
    tiles: &[(i64, i64)],
    seconds: f64,
    pokes: &[(f64, Poke)],
) -> Vec<(f64, (f64, f64), bool)> {
    walk_hits(pack, key, tiles, seconds, pokes).0
}

/// `walk`, also returning the enemy's hits.
fn walk_hits(
    pack: &Pack,
    key: &'static str,
    tiles: &[(i64, i64)],
    seconds: f64,
    pokes: &[(f64, Poke)],
) -> (Vec<(f64, (f64, f64), bool)>, Vec<Hit>) {
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = tiles
        .iter()
        .enumerate()
        .map(|(i, &(row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row,
                "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({key: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.content_mut().insert(Watched(key));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            let key = b.content().get::<Watched>().unwrap().0;
            if d.source.is_some_and(|s| b.actors()[s].key() == key) {
                let hit = Hit {
                    time: b.time(),
                    target,
                    attack: d.is_attack(),
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    let mut trail = Vec::new();
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        let Some(i) =
            (0..b.actors().len()).find(|&i| b.actors()[i].key() == key && b.actors()[i].is_alive())
        else {
            continue;
        };
        let now = b.time();
        for &(_, poke) in pokes.iter().filter(|(at, _)| (now - at).abs() < 0.5 / 30.) {
            match poke {
                Poke::Hurt(share) => {
                    let mut hit =
                        crate::support::ordinary_damage(None, DamageType::True, b.actors()[i].max_hp() * share);
                    hit.ignore_select = true;
                    b.deal_damage(i, hit);
                }
                Poke::Palsy(stacks) => b.apply_palsy(Some(0), i, stacks),
                Poke::Status(status, span) => {
                    b.status(0, i, status, span);
                }
                Poke::Ally(j, status, span) => {
                    b.status(j, j, status, span);
                }
                Poke::Slow(pct) => {
                    b.apply_strongest(
                        i,
                        "slowdown",
                        1e9,
                        -pct,
                        json!({"movePct": pct, "aspdPct": pct}),
                        None,
                    );
                }
                _ => unimplemented!(),
            }
        }
        let palsied = b.actors()[i].buffs().iter().any(|buff| buff.key == "palsy");
        trail.push((now, b.actors()[i].position(), palsied));
    }
    (trail, b.content_mut().get_or_default::<Hits>().0.clone())
}

// An enemy stands still while it casts, plus one frame on each side: the frame it picks the skill and
// the frame it goes back to moving. mpbarr's 2.5 s cast (75 frames) on the way stops it for 77.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_stands_while_it_casts() {
    let pack = support::pack();
    let trail = walk(pack, MPBARR, &[], 8., &[]);
    let still: Vec<f64> = trail
        .windows(2)
        .filter(|w| w[0].1 == w[1].1)
        .map(|w| w[1].0)
        .collect();
    let first = still
        .windows(2)
        .take_while(|w| (w[1] - w[0] - 1. / 30.).abs() < 1e-6)
        .count()
        + 1;
    assert_eq!((still.len(), first), (77, 77), "still at {still:?}");
}

const MPBARR: &str = "enemy_10077_mpbarr";

const LYSYTB_2: &str = "enemy_1252_lysytb_2";

// Palsy cancels an enemy's attack as it would strike, and the enemy then neither moves nor attacks for
// 0.5 s, blocked or not. The ranged lysytb_2 shooting an operator beside the road stands for 14 frames
// after the palsied shot.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn palsy_stands_the_enemy_for_half_a_second() {
    let pack = support::pack();
    let trail = walk(pack, LYSYTB_2, &[(10, 8)], 8., &[(0.5, Poke::Palsy(1))]);
    let spent = trail
        .windows(2)
        .position(|w| w[0].2 && !w[1].2)
        .expect("the palsy never went off")
        + 1;
    let still = trail[spent..]
        .windows(2)
        .take_while(|w| w[0].1 == w[1].1)
        .count();
    assert_eq!(
        still,
        14,
        "{:?}",
        &trail[spent.saturating_sub(20)..(spent + 30).min(trail.len())]
    );
}

// 迟钝 slows an enemy's skill timers and clips along with its attack and movement speeds. At half speed
// mpbarr's first 3 s wait takes 6 s and the 2.5 s cast 5 s, stood for 150 + 2 frames.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slowdown_slows_an_enemy_skill_timer_and_its_clip() {
    let pack = support::pack();
    let trail = walk(pack, MPBARR, &[], 12., &[(1. / 30., Poke::Slow(-0.5))]);
    let still: Vec<f64> = trail
        .windows(2)
        .filter(|w| w[0].1 == w[1].1)
        .map(|w| w[1].0)
        .collect();
    let first = still
        .windows(2)
        .take_while(|w| (w[1] - w[0] - 1. / 30.).abs() < 1e-6)
        .count()
        + 1;
    assert!(
        (still[0] - 6.).abs() < 0.1 && first == 152,
        "{first} still from {still:?}"
    );
}

// The clip's strike point moves with its rate: under 迟钝 of 0.5 mpbarr's cart comes 1.8 s into its 5 s
// cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slowdown_delays_the_carts_summon_with_its_clip() {
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([]);
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": MPBARR, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({MPBARR: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let (mut terminal, mut last, mut still, mut cart) = (None, None, None, None);
    while b.time() < 12. && cart.is_none() {
        support::step(&mut b).unwrap();
        let Some(i) =
            terminal.or_else(|| (0..b.actors().len()).find(|&i| b.actors()[i].key() == MPBARR))
        else {
            continue;
        };
        if terminal.is_none() {
            terminal = Some(i);
            b.apply_strongest(
                i,
                "slowdown",
                1e9,
                0.5,
                json!({"movePct": -0.5, "aspdPct": -0.5}),
                None,
            );
        }
        let at = b.actors()[i].position();
        if still.is_none() && last == Some(at) {
            still = Some(b.time() - 1. / 30.);
        }
        last = Some(at);
        if (0..b.actors().len())
            .any(|j| j != i && b.actors()[j].is_enemy() && b.actors()[j].is_alive())
        {
            cart = Some(b.time());
        }
    }
    let (still, cart) = (still.expect("no cast"), cart.expect("no cart"));
    assert!(
        (cart - still - 1.8).abs() < 0.1,
        "cart {} s into the cast",
        cart - still
    );
}

/// When `key` first stands still for a cast and when its first child appears; with `kill_after`, the parent is killed
/// that long into the cast.
fn cast_and_child(pack: &Pack, key: &'static str, kill_after: Option<f64>) -> (f64, Option<f64>) {
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([]);
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    // a second one far off keeps the round going after the first falls
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 2, "interval": 25, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({key: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let (mut parent, mut last, mut still, mut child) = (None, None, None, None);
    while b.time() < 20. && child.is_none() && b.result.is_none() {
        support::step(&mut b).unwrap();
        let Some(i) =
            parent.or_else(|| (0..b.actors().len()).find(|&i| b.actors()[i].key() == key))
        else {
            continue;
        };
        parent = Some(i);
        if (0..b.actors().len())
            .any(|j| j != i && b.actors()[j].is_enemy() && b.actors()[j].is_alive())
        {
            child = Some(b.time());
            break;
        }
        if !b.actors()[i].is_alive() {
            continue;
        }
        let at = b.actors()[i].position();
        if still.is_none() && last == Some(at) {
            still = Some(b.time() - 1. / 30.);
        }
        last = Some(at);
        if let (Some(start), Some(after)) = (still, kill_after)
            && b.time() >= start + after - 1e-9
        {
            b.kill_wave_actor(i, None);
        }
    }
    (still.expect("no cast"), child)
}

const WDARFT: &str = "enemy_1321_wdarft";

// The bugs come 0.7 s after the drone's cast starts, even when the drone is shot down meanwhile.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_drones_bugs_come_seven_tenths_into_its_cast_even_if_it_falls() {
    let pack = support::pack();
    let (still, child) = cast_and_child(pack, WDARFT, None);
    let child = child.expect("no bugs");
    assert!(
        (child - still - 0.7).abs() < 1.5 / 30.,
        "bugs {} s into the cast",
        child - still
    );
    let (still, child) = cast_and_child(pack, WDARFT, Some(0.3));
    let child = child.expect("no bugs after the drone fell");
    assert!(
        (child - still - 0.7).abs() < 1.5 / 30.,
        "bugs {} s into the cast",
        child - still
    );
}

// They come 1, 0 and -1 tiles beside where the drone cast, and the wave waits for them.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_last_drones_bugs_come_a_tile_apart_after_it_falls() {
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([]);
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": WDARFT, "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let drone = |b: &Battle| (0..b.actors().len()).find(|&i| b.actors()[i].key() == WDARFT);
    let mut last = None;
    let (x, y) = loop {
        assert!(b.time() < 20., "no cast");
        support::step(&mut b).unwrap();
        let Some(i) = drone(&b) else { continue };
        let at = b.actors()[i].position();
        if last == Some(at) {
            b.kill_wave_actor(i, None);
            break at;
        }
        last = Some(at);
    };
    let fell = b.time();
    let bugs = loop {
        assert!(b.result.is_none() && b.time() < fell + 1., "no bugs");
        let bugs: Vec<_> = b
            .actors()
            .iter()
            .filter(|a| a.is_enemy() && a.is_alive())
            .map(|a| a.position())
            .collect();
        if !bugs.is_empty() {
            break bugs;
        }
        support::step(&mut b).unwrap();
    };
    assert_eq!(bugs.len(), 3);
    for (bug, dx) in bugs.iter().zip([1., 0., -1.]) {
        assert!((bug.0 - x - dx).abs() < 0.1 && (bug.1 - y).abs() < 0.1, "{bugs:?} around {x} {y}");
    }
}

// The splash covers the struck unit's tile and the four beside it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wdrrl_2_first_blow_reaches_beside_its_target_and_not_across_the_corner() {
    let pack = support::pack();
    let (hits, _) = run(pack, "enemy_1320_wdrrl_2", &[(9, 10), (10, 10), (10, 11)], 30.);
    // A crate of the stage at (10, 9) blocks it.
    assert_eq!(hits.iter().find(|h| h.attack).map(|h| h.target), Some(3), "{hits:?}");
    let splashed: Vec<_> = hits.iter().filter(|h| !h.attack).map(|h| h.target).collect();
    assert_eq!(splashed, [1], "{hits:?}");
}

// The siege leader's attack (wind-up 0.4 s) comes every 4 s; on a ready frame it casts C4 in its
// place, which lasts 4.8 s. No attack can start during the cast, so the next one starts as the cast
// ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_starts_no_attack_while_it_casts() {
    let pack = support::pack();
    let (hits, _) = run(pack, CQBW, &[(9, 10)], 30.);
    let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    let k = attacks
        .windows(2)
        .position(|w| w[1] - w[0] > 4.5)
        .expect("no cast");
    let cast = attacks[k] + 4. - 0.4;
    assert!(
        attacks[k + 1] >= cast + 4.8 + 0.4 - 1e-6,
        "attack {} s after the cast began: {hits:?}",
        attacks[k + 1] - cast
    );
}

const DEKGHT: &str = "enemy_1513_dekght";

// As the charge's cast ends it restarts the knight's main attack in full: the next attack comes a whole
// interval after the cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_charge_restarts_the_knights_attack_as_it_ends() {
    let pack = support::pack();
    let (_, hits) = walk_hits(pack, DEKGHT, &[(9, 8)], 40., &[]);
    let strike = hits.iter().find(|h| !h.attack).expect("no charge").time;
    // The strike falls 4 - 2.133 + 1.1 s into the 4 s cast.
    let end = strike - (4. - 64. / 30. + 33. / 30.) + 4.;
    let next = hits
        .iter()
        .find(|h| h.attack && h.time > strike)
        .expect("no attack after")
        .time;
    assert!(
        next - end > 4.,
        "attack {} s after the charge ended: {hits:?}",
        next - end
    );
}

// A stun ends the charge: it never strikes, and the main attack comes a whole interval after it, here well before the
// 4 s the charge would have lasted are over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stunned_charge_neither_strikes_nor_holds_the_knights_attack() {
    let pack = support::pack();
    let (_, hits) = walk_hits(pack, DEKGHT, &[(9, 8)], 40., &[]);
    let strike = hits.iter().find(|h| !h.attack).expect("no charge").time;
    let begun = strike - (4. - 64. / 30. + 33. / 30.);
    let (_, hits) = walk_hits(pack, DEKGHT, &[(9, 8)], 40., &[(begun + 1., Poke::Slow(1.)), (begun + 1., Poke::Status(Status::Stun, 0.5))]);
    assert!(hits.iter().all(|h| h.attack || h.time > strike + 1.), "{hits:?}");
    let next = hits.iter().find(|h| h.attack && h.time > begun + 1.).expect("no attack after").time;
    // At twice the speed the interval is 2 s; the attack strikes 1.1 s in.
    assert!((next - (begun + 1. + 2. + 1.1)).abs() < 0.2, "attack {} s after the stun: {hits:?}", next - begun - 1.);
}

// Its grenade flies at 5 tiles a second from the frame after and lands 5 frames on.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slowdown_widens_the_attack_clips_cap() {
    let pack = support::pack();
    let (hits, _, _) = run_traced(pack, CQBW, &[(9, 10)], 10., &[(0.2, Poke::Slow(-0.5))]);
    let second = hits
        .iter()
        .filter(|h| h.attack)
        .nth(1)
        .expect("no second attack")
        .time;
    assert!(
        (second - 7.967 - 0.6 - 0.167).abs() < 0.02,
        "the second shot at {second}: {hits:?}"
    );
}

// Status resistance takes a palsy stack off every clamp(10 × (1 − resistance), 0.03, 10) s, 5 s at 抵抗's
// 0.5, once the bearer has both. With resistance from 0.5 s, the timer starts with the palsy at 3.5 s and
// the single stack goes at 8.5 s. (The palsy comes after the cast begun at 3.033 s: a cast begun under
// palsy would spend the stack after 2 s.)
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn resistance_sheds_palsy_from_when_the_palsy_comes() {
    let pack = support::pack();
    let pokes = [
        (0.5, Poke::Status(Status::Resist, 30.)),
        (3., Poke::Palsy(1)),
    ];
    let (_, _, buffs) = run_traced(pack, MPBARR, &[], 12., &pokes);
    let gone = buffs
        .iter()
        .find(|(_, k)| k == "-palsy")
        .expect("the palsy stayed")
        .0;
    assert!(
        (gone - 8.).abs() < 0.05,
        "the palsy went at {gone}: {buffs:?}"
    );
}

const MDGINT: &str = "enemy_1092_mdgint";

// Palsy cancels an attack begun under it at its strike, or 2 s after it began if that is sooner. The
// giant's strike comes 2.767 s into its attack, so the palsy takes it 2 s after the giant stops at its
// blocker.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn palsy_takes_a_slow_attack_two_seconds_in() {
    let pack = support::pack();
    let trail = walk(pack, MDGINT, &[(9, 8)], 20., &[(0.5, Poke::Palsy(1))]);
    let stop = trail
        .windows(2)
        .find(|w| w[0].1 == w[1].1)
        .expect("never stopped")[0]
        .0;
    let gone = trail
        .iter()
        .find(|t| t.0 > stop && !t.2)
        .expect("the palsy stayed")
        .0;
    assert!(
        (gone - stop - 2.).abs() < 0.1,
        "the palsy went {} s after the giant stopped",
        gone - stop
    );
}

const MPPLAI: &str = "enemy_10081_mpplai";

// Blocked, the translator changes to its ghost form in a 2 s cast. Under 迟钝 of 0.5 the change still
// comes 2 s in, but the cast, and the translator's stand, lasts 2 / 0.5 = 4 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_slowed_translator_stands_through_its_stretched_change() {
    let pack = support::pack();
    let trail = walk(pack, MPPLAI, &[(9, 8)], 20., &[(0.2, Poke::Slow(-0.5))]);
    let stop = trail
        .windows(2)
        .position(|w| w[0].1 == w[1].1)
        .expect("never stopped");
    let still = trail[stop..]
        .windows(2)
        .take_while(|w| w[0].1 == w[1].1)
        .count();
    assert!(
        (still as f64 / 30. - 4.).abs() < 0.15,
        "stood {} s: {:?}",
        still as f64 / 30.,
        &trail[stop..stop + 3]
    );
}

/// The times of the enemy's attack hits and of its skill hits (those not landing with an attack hit, such as an
/// attack's elemental rider), each once.
fn attacks_and_skills(hits: &[Hit]) -> (Vec<f64>, Vec<f64>) {
    let mut attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    attacks.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let mut skills: Vec<f64> = hits
        .iter()
        .filter(|h| !h.attack && !attacks.iter().any(|&t| (t - h.time).abs() < 1e-6))
        .map(|h| h.time)
        .collect();
    skills.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    (attacks, skills)
}

const MLASRT: &str = "enemy_1183_mlasrt";

// The power attack costs 3 SP. Each attack gains 1 SP as it strikes, and on the frame the fourth would
// start the skill takes its place. Its 2 s clip shoots at 1.5 s, where an attack shoots at 7/6 s; the
// next attack starts a full 5 s interval after the cast began. Both shots fly 0.1 s to the operator
// beside it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlasrt_power_attack_is_its_own_cast_after_three_hits() {
    let pack = support::pack();
    let (hits, _) = run(pack, MLASRT, &[(9, 10)], 45.);
    let (attacks, skills) = attacks_and_skills(&hits);
    assert!(skills.len() >= 2, "{hits:?}");
    let between = attacks
        .iter()
        .filter(|&&t| t > skills[0] && t < skills[1])
        .count();
    assert_eq!(between, 3, "{attacks:?} {skills:?}");
    let before = attacks
        .iter()
        .copied()
        .filter(|&t| t < skills[0])
        .last()
        .unwrap();
    let after = attacks.iter().copied().find(|&t| t > skills[0]).unwrap();
    assert!(
        (skills[0] - before - (5. - 7. / 6. + 1.5 + 1. / 30.)).abs() < 0.04,
        "{attacks:?} {skills:?}"
    );
    assert!(
        (after - skills[0] - (5. + 7. / 6. - 1.5 + 1. / 30.)).abs() < 0.04,
        "{attacks:?} {skills:?}"
    );
}

// Ranged attacks gain SP at launch. SP gain pauses while a skill casts. The
// power shot at an operator 8 tiles away flies 0.8 s and lands after the 2 s cast has ended, but it left
// within the cast: it gains nothing, and three attacks still come between power shots.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlasrt_power_shot_landing_after_its_cast_gains_no_sp() {
    let pack = support::pack();
    let (hits, _) = run(pack, MLASRT, &[(9, 1)], 60.);
    let (attacks, skills) = attacks_and_skills(&hits);
    assert!(skills.len() >= 3, "{hits:?}");
    let before = attacks.iter().filter(|&&t| t < skills[0]).count();
    let between = |k: usize| {
        attacks
            .iter()
            .filter(|&&t| t > skills[k] && t < skills[k + 1])
            .count()
    };
    assert_eq!(
        (before, between(0), between(1)),
        (3, 3, 3),
        "{attacks:?} {skills:?}"
    );
}

const JAKILL: &str = "enemy_1516_jakill";

// The iron sand storm (3 SP) is cast on the frame the fourth attack would start. Its 2.066667 s clip
// shoots at 1.466667 s: an arts projectile (speed 10) at each of 2 targets in range, each hit stunning.
// The attacks it replaces shoot at 0.933333 s, their orbs also flying at speed 10.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jakill_iron_sand_storm_shoots_two_targets_from_its_own_clip() {
    let pack = support::pack();
    let (hits, _) = run(pack, JAKILL, &[(9, 10), (10, 10)], 30.);
    let (attacks, skills) = attacks_and_skills(&hits);
    let first = *skills.first().expect("no storm");
    let storm: Vec<&Hit> = hits
        .iter()
        .filter(|h| !h.attack && h.time >= first && h.time < first + 0.2)
        .collect();
    let mut struck: Vec<usize> = storm.iter().map(|h| h.target).collect();
    struck.sort();
    struck.dedup();
    assert_eq!(struck, [0, 1], "{hits:?}");
    assert_eq!(
        attacks.iter().filter(|&&t| t < first).count(),
        3,
        "{hits:?}"
    );
    let flight = |target: usize| if target == 0 { 0.1 } else { 2_f64.sqrt() / 10. };
    let last = hits
        .iter()
        .filter(|h| h.attack && h.time < first)
        .last()
        .unwrap();
    let cast = last.time - flight(last.target) - 28. / 30. + 4.;
    let on_near = storm.iter().find(|h| h.target == 0).unwrap().time;
    assert!(
        (on_near - cast - 44. / 30. - 0.1).abs() < 0.05,
        "{} s into the cast: {hits:?}",
        on_near - cast
    );
}

// Reborn, the killer's armor piercing (3 SP) stretches its 1.133333 s clip to the 2.5 s interval, 2.206
// times slower: its two strikes fall 0.809 s into the cast and 0.441 s later. It comes in place of every
// fourth attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jakill_armor_piercing_strikes_on_its_own_clip() {
    let pack = support::pack();
    let (hits, _, _) = run_traced(pack, JAKILL, &[(9, 9)], 40., &[(1., Poke::Hurt(1.))]);
    let (attacks, skills) = attacks_and_skills(&hits);
    let skills: Vec<f64> = skills.into_iter().filter(|&t| t > 5.).collect();
    assert!(skills.len() >= 4, "{hits:?}");
    assert!(
        (skills[1] - skills[0] - 0.2 * 2.5 / (34. / 30.)).abs() < 0.04,
        "{skills:?}"
    );
    let between = attacks
        .iter()
        .filter(|&&t| t > skills[1] && t < skills[2])
        .count();
    assert_eq!(between, 3, "{attacks:?} {skills:?}");
}

const ACTRPB: &str = "enemy_9019_actrpb";
const ACTRPC: &str = "enemy_9020_actrpc";

// actrpb's skill (4 SP) is cast in place of the fifth attack, its 3 s clip stretched to the 4.5 s
// interval. Its shot leaves 2.55 s into the cast at speed 15 and strikes the first target itself, then
// bounces at speed 6 to the operator beside it. The attacks shoot at 1.133333 s, their orbs flying at
// speed 10.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn actrpb_bounce_is_its_own_cast_and_strikes_its_first_target() {
    let pack = support::pack();
    let (hits, _) = run(pack, ACTRPB, &[(9, 10), (10, 10)], 45.);
    let (attacks, skills) = attacks_and_skills(&hits);
    let first = *skills.first().expect("no bounce");
    assert_eq!(
        attacks.iter().filter(|&&t| t < first).count(),
        4,
        "{hits:?}"
    );
    let flight = |target: usize| if target == 0 { 0.1 } else { 2_f64.sqrt() / 10. };
    let last = hits
        .iter()
        .filter(|h| h.attack && h.time < first)
        .last()
        .unwrap();
    let cast = last.time - flight(last.target) - 34. / 30. + 4.5;
    let reach = hits.iter().find(|h| (h.time - first).abs() < 1e-6).unwrap();
    let flown = if reach.target == 0 {
        1. / 15.
    } else {
        2_f64.sqrt() / 15.
    };
    assert!(
        (first - cast - 1.7 * 1.5 - flown).abs() < 0.05,
        "{} s into the cast: {hits:?}",
        first - cast
    );
    let next = hits
        .iter()
        .find(|h| !h.attack && h.time > first + 1e-6)
        .expect("no bounce on");
    assert!(
        next.target != reach.target && (next.time - first - 1. / 6.).abs() < 0.05,
        "{hits:?}"
    );
    // Each reach is two hits, the blow and the erosion.
    let mut reached: Vec<usize> =
        hits.iter().filter(|h| !h.attack && h.time > first - 1e-6 && h.time < first + 1.).map(|h| h.target).collect();
    reached.dedup();
    let (a, c) = (reach.target, next.target);
    assert_eq!(reached, [a, c, a, c], "{hits:?}");
}

// actrpc's skill (2 SP) is cast in place of the third attack, its 6.966667 s clip squeezed into the 4.5 s
// interval (0.646 times): ten shots (speed 10), from 1.033333 s every 0.5 s of the clip, and no attack
// hit with them.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn actrpc_volley_is_its_own_cast_of_ten_shots() {
    let pack = support::pack();
    let (hits, _) = run(pack, ACTRPC, &[(9, 10)], 30.);
    let (attacks, skills) = attacks_and_skills(&hits);
    let first = *skills.first().expect("no volley");
    assert_eq!(
        attacks.iter().filter(|&&t| t < first).count(),
        2,
        "{hits:?}"
    );
    let volley: Vec<f64> = skills.iter().copied().filter(|&t| t < first + 4.).collect();
    assert_eq!(volley.len(), 10, "{hits:?}");
    let scale = 4.5 / (209. / 30.);
    let last = attacks
        .iter()
        .copied()
        .filter(|&t| t < first)
        .last()
        .unwrap();
    let cast = last - 0.1 - 34. / 30. + 4.5;
    for (k, t) in volley.iter().enumerate() {
        let at = cast + (31. / 30. + 0.5 * k as f64) * scale + 0.1;
        assert!(
            (t - at).abs() < 0.05,
            "shot {k} at {} s into the cast: {volley:?}",
            t - cast
        );
    }
}

const DFAT: &str = "enemy_1362_dfat";

// The stun attack (3 SP) is cast on the frame the fourth attack on the blocker would start: it strikes
// 0.566667 s into its own clip, where an attack strikes at 0.533333 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dfat_stun_attack_strikes_from_its_own_clip() {
    let pack = support::pack();
    let (_, hits) = walk_hits(pack, DFAT, &[(9, 8)], 30., &[]);
    let (attacks, skills) = attacks_and_skills(&hits);
    let first = *skills.first().expect("no StunAttack");
    let before: Vec<f64> = attacks.iter().copied().filter(|&t| t < first).collect();
    assert_eq!(before.len(), 3, "{hits:?}");
    assert!(
        (first - before[2] - (4. - 16. / 30. + 17. / 30.)).abs() < 0.04,
        "{hits:?}"
    );
}

// Unblocked, the stun attack also takes ground allies within 1 tile. With SP gained on its blocker
// (silenced, so the skill waits), and the blocker then asleep, the dfat walks on and stops beside an
// operator next to the road to strike it with the stun attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dfat_stops_to_cast_stun_attack_unblocked() {
    let pack = support::pack();
    let pokes = [
        (0.1, Poke::Status(Status::Silence, 16.)),
        (16.2, Poke::Ally(0, Status::Sleep, 60.)),
    ];
    let (trail, hits) = walk_hits(pack, DFAT, &[(9, 8), (10, 6)], 30., &pokes);
    assert!(
        hits.iter().filter(|h| h.attack && h.target == 0).count() >= 3,
        "{hits:?}"
    );
    let strike = hits
        .iter()
        .find(|h| !h.attack && h.target == 1)
        .expect("no StunAttack beside the road")
        .time;
    assert!(
        !hits
            .iter()
            .any(|h| h.attack && h.target == 1 && h.time < strike),
        "{hits:?}"
    );
    let at = |t: f64| trail.iter().find(|s| s.0 >= t - 1e-6).unwrap().1;
    let near = |t: f64| {
        trail
            .iter()
            .filter(|s| (s.0 - t).abs() < 1.2)
            .map(|s| (s.0, s.1))
            .collect::<Vec<_>>()
    };
    assert!(at(16.2).0 > at(strike).0 + 0.5, "{:?}", near(strike));
    assert_eq!(at(strike - 0.5), at(strike + 0.9), "{:?}", near(strike));
}

const SFDEN: &str = "enemy_1209_sfden";
const MPCAR: &str = "enemy_10073_mpcar";

/// mpbarr walking act3autochess_m04's lower gate into an operator on (9, 9): the times its attacks strike
/// the operator and the times a cart appears. The operator retreats at the first strike `retreat` seconds
/// or more after the first cart that came while it was blocked.
fn mpbarr_carts(pack: &Pack, retreat: f64, seconds: f64) -> (Vec<f64>, Vec<f64>) {
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": 9,
        "col": 9, "dir": "RIGHT", "items": []}]);
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": MPBARR, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({MPBARR: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.content_mut().insert(Watched(MPBARR));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            if d.is_attack() && d.source.is_some_and(|s| b.actors()[s].key() == MPBARR) {
                let hit = Hit {
                    time: b.time(),
                    target,
                    attack: true,
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    let (mut carts, mut seen, mut blocked_cart, mut struck) = (Vec::new(), 0, None, 0);
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        let now = b.time();
        let count = b.actors().iter().filter(|a| a.key() == MPCAR).count();
        if count > seen {
            carts.push(now);
            seen = count;
            let barr = b.actors().iter().find(|a| a.key() == MPBARR).unwrap();
            if blocked_cart.is_none() && barr.blocker().is_some() {
                blocked_cart = Some(now);
            }
        }
        let strikes = b.content().get::<Hits>().map_or(0, |h| h.0.len());
        if strikes > struck
            && blocked_cart.is_some_and(|t| now >= t + retreat)
            && b.actors()[0].is_alive()
        {
            b.retreat(0, DeathReason::Retreat, false, false);
        }
        struck = strikes;
    }
    let hits = b
        .content()
        .get::<Hits>()
        .map_or_else(Vec::new, |h| h.0.iter().map(|h| h.time).collect());
    (hits, carts)
}

// An enemy skill is picked only on a frame the main attack is ready; it takes that attack's place and
// restarts the attack's full interval. Blocked, the sfden strikes every 91 frames (3 s and a frame), and twice 182
// frames pass without a strike: the shields (first after 5 s, then every 1.4 + 15 s) each take the place of one attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_waits_for_the_attack_and_restarts_it() {
    let pack = support::pack();
    let (hits, blocked) = run(pack, SFDEN, &[(9, 9)], 30.);
    assert!(blocked > 0.99, "{blocked}");
    let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    let gaps: Vec<f64> = attacks.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        gaps.iter()
            .all(|g| (g - 91. / 30.).abs() < 1e-6 || (g - 182. / 30.).abs() < 1e-6),
        "{attacks:?}"
    );
    assert_eq!(
        gaps.iter().filter(|g| (*g - 182. / 30.).abs() < 1e-6).count(),
        2,
        "{attacks:?}"
    );
}

// Unblocked, mpbarr has only an empty attack that is always ready; blocked, a 2 s melee that strikes
// 0.667 s in. Its spawn skill (first after 3 s, cooldown 5 s, a 2.5 s cast whose cart appears 0.9 s in)
// waits for the melee when blocked and starts 2 - 0.667 s after a strike. Released, it waits only for
// its own timer (5 s from the last cast's end).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_empty_attack_leaves_a_skill_to_its_own_timer() {
    let pack = support::pack();
    let (strikes, carts) = mpbarr_carts(pack, 5.5, 20.);
    assert!(
        carts.len() >= 2 && strikes.len() >= 4,
        "{strikes:?} {carts:?}"
    );
    let first = carts[0] - 0.9 - 1. / 30.;
    let before = strikes
        .iter()
        .copied()
        .filter(|&t| t < first)
        .last()
        .expect("no strike before the first cast");
    assert!(
        (first - before - (2. - 0.667 + 1. / 30.)).abs() < 0.02,
        "cast {first} after the strike at {before}"
    );
    let last = *strikes.last().unwrap();
    let second = carts[1] - 0.9 - 1. / 30.;
    assert!(
        second > last && second >= first + 2.5 + 5. - 1e-6,
        "{strikes:?} {carts:?}"
    );
    assert!(
        second < last + 2. - 0.667 - 0.02,
        "cast {second} waited for the melee after {last}: {strikes:?}"
    );
}

const MDROCK: &str = "enemy_1511_mdrock";

// The shield refresh (first after 17 s, cooldown 17 s) is a 1.333 s cast that takes the place of a ready
// attack, like any other enemy skill. Shielded (attack speed +50), the blocked mdrock strikes every 91 frames,
// and each refresh leaves a gap of 182: one past the first 17 s, one 1.333 + 17 s after it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mdrock_refreshes_its_shield_in_place_of_an_attack() {
    let pack = support::pack();
    let (hits, blocked) = run(pack, MDROCK, &[(9, 9)], 45.);
    assert!(blocked > 0.99, "{blocked}");
    let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    let gaps: Vec<f64> = attacks.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        gaps.iter()
            .all(|g| (g - 91. / 30.).abs() < 1e-6 || (g - 182. / 30.).abs() < 1e-6),
        "{attacks:?}"
    );
    let refreshed: Vec<f64> = attacks
        .windows(2)
        .filter(|w| (w[1] - w[0] - 182. / 30.).abs() < 1e-6)
        .map(|w| w[0] + 3.)
        .collect();
    assert_eq!(refreshed.len(), 2, "{attacks:?}");
    assert!(
        refreshed[0] >= 17. && refreshed[1] - refreshed[0] >= 40. / 30. + 17. - 1e-6,
        "{attacks:?}"
    );
}

/// When the buff `key` first came on the enemy, from `run_traced`'s record (taken after the step it came in).
fn buff_on(buffs: &[(f64, String)], key: &str) -> Option<f64> {
    buffs.iter().find(|(_, k)| k == key).map(|&(t, _)| t)
}

// The crowns' blink and the balloon's takeoff are used only while blocked, on the frame the next melee
// would start. Blink (first after 15 s) waits for the crowns' 2.8 s melee, takeoff (first after 1 s) for
// the balloon's 2 s one; their strikes come 0.467 s and 0.7 s into the attack clips.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_combat_skill_waits_for_the_melee() {
    let pack = support::pack();
    for (key, buff, interval) in [
        ("enemy_1502_crowns", "ab:blink", 2.8),
        ("enemy_2004_balloon", "ab:takeoffTrigger", 2.),
    ] {
        let (hits, _, buffs) = run_traced(pack, key, &[(9, 9)], 20., &[]);
        let cast = buff_on(&buffs, buff).unwrap_or_else(|| panic!("{key} never cast: {buffs:?}"))
            - 1. / 30.;
        let before = hits
            .iter()
            .filter(|h| h.attack && h.time < cast)
            .last()
            .expect("no strike before")
            .time;
        let early = before + interval - cast;
        assert!(
            early > 0.4 && early < 0.8,
            "{key} cast {early} s before the strike due at {}: {hits:?}",
            before + interval
        );
    }
}

/// `run_traced` on act3autochess_m04 with a second enemy, `other`, pinned at `at` (x, y) beside the
/// watched one (at x 9, y 9). Returns the watched enemy's hits, each time a buff key appeared on `other`
/// (or, as `-key`, left it), and when `other` died. Each `pokes` entry is done at its `.0` to the watched
/// enemy (`.1` false) or to `other` (`.1` true).
fn run_pair(
    pack: &Pack,
    key: &'static str,
    other: &'static str,
    at: (f64, f64),
    tiles: &[(i64, i64)],
    seconds: f64,
    pokes: &[(f64, bool, Poke)],
) -> (Vec<Hit>, Vec<(f64, String)>, Option<f64>) {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = tiles
        .iter()
        .enumerate()
        .map(|(i, &(row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row,
                "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    // act3autochess_m04: no crate in the way.
    spec["stageId"] = json!("act3autochess_m04");
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] = json!([
        {"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0},
        {"time": 0, "enemyKey": other, "count": 1, "interval": 1, "routeIndex": 0}
    ]);
    spec["enemyOverrides"] = json!({key: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.content_mut().insert(Watched(key));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            let key = b.content().get::<Watched>().unwrap().0;
            if d.source.is_some_and(|s| b.actors()[s].key() == key) {
                let hit = Hit {
                    time: b.time(),
                    target,
                    attack: d.is_attack(),
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    let pin = |b: &mut Battle, i: usize, at: (f64, f64)| {
        b.actor_mut(i).set_position(at);
        let mut hold = Buff::new("test:hold", Value::Null);
        hold.persist = true;
        hold.flags = json!({"noMove": true});
        b.actor_mut(i).put(hold);
    };
    let (mut me, mut them): (Option<usize>, Option<usize>) = (None, None);
    let (mut buffs, mut on, mut died) = (Vec::new(), Vec::<String>::new(), None);
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        let find = |b: &Battle, k: &str| {
            (0..b.actors().len()).find(|&i| b.actors()[i].key() == k && b.actors()[i].is_alive())
        };
        if me.is_none()
            && let Some(i) = find(&b, key)
        {
            pin(&mut b, i, (9., 9.));
            me = Some(i);
        }
        // The other may be gone on its first frame (a soul the wizard picks up as both spawn).
        if them.is_none()
            && let Some(j) = (0..b.actors().len()).find(|&j| b.actors()[j].key() == other)
        {
            pin(&mut b, j, at);
            them = Some(j);
        }
        let (Some(i), Some(j)) = (me, them) else {
            continue;
        };
        if died.is_none() && !b.actors()[j].is_alive() {
            died = Some(b.time());
        }
        let now: Vec<String> = b.actors()[j]
            .buffs()
            .iter()
            .map(|buff| buff.key.to_string())
            .collect();
        for k in now.iter().filter(|k| !on.contains(k)) {
            buffs.push((b.time(), k.clone()));
        }
        for k in on.iter().filter(|k| !now.contains(k)) {
            buffs.push((b.time(), format!("-{k}")));
        }
        on = now;
        let t = b.time();
        for &(_, to_other, poke) in pokes.iter().filter(|(at, _, _)| (t - at).abs() < 0.5 / 30.) {
            let target = if to_other { j } else { i };
            match poke {
                Poke::Status(status, span) => {
                    b.status(0, target, status, span);
                }
                Poke::Hurt(share) => {
                    let mut hit = crate::support::ordinary_damage(
                        None,
                        DamageType::True,
                        b.actors()[target].max_hp() * share,
                    );
                    hit.ignore_select = true;
                    b.deal_damage(target, hit);
                }
                _ => unimplemented!(),
            }
        }
    }
    assert!(
        me.is_some() && them.is_some(),
        "{key} or {other} never spawned"
    );
    let hits = b
        .content()
        .get::<Hits>()
        .map_or_else(Vec::new, |hits| hits.0.clone());
    (hits, buffs, died)
}

const ACFORT: &str = "enemy_9009_acfort";
const YOKAI: &str = "enemy_1005_yokai";

// The cloud's 4 s cast grabs the flying enemy beside it 0.633333 s in. The grab stays on the target
// and kills it 4 s later, even when the cloud is stunned after the grab. Stunned before the grab, the
// cloud grabs nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acfort_grabs_on_its_clip_event_and_the_kill_outlives_the_cast() {
    let pack = support::pack();
    let grab = |buffs: &[(f64, String)]| {
        buffs
            .iter()
            .find(|(_, k)| k == "ab:devoured")
            .map(|&(t, _)| t)
    };
    let (_, buffs, died) = run_pair(pack, ACFORT, YOKAI, (10., 9.), &[], 20., &[]);
    let at = grab(&buffs).expect("no grab");
    assert!(
        died.is_some_and(|t| (t - at - 4.).abs() < 0.05),
        "grab {at} death {died:?}"
    );
    let cast = at - 0.633333;
    let stun_after = [(at + 1., false, Poke::Status(Status::Stun, 1.))];
    let (_, buffs, died) = run_pair(pack, ACFORT, YOKAI, (10., 9.), &[], 20., &stun_after);
    assert_eq!(grab(&buffs), Some(at), "{buffs:?}");
    assert!(
        died.is_some_and(|t| (t - at - 4.).abs() < 0.05),
        "grab {at} death {died:?}"
    );
    let stun_before = [(cast + 0.3, false, Poke::Status(Status::Stun, 1.))];
    let (_, buffs, _) = run_pair(pack, ACFORT, YOKAI, (10., 9.), &[], at + 1., &stun_before);
    assert_eq!(grab(&buffs), None, "cast at {cast}: {buffs:?}");
}

// The cloud gains 1 SP when its grab ends, however it ends: killed by something else under the grab, the
// target still feeds the fire weapon (1 SP).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acfort_gains_sp_when_its_grabbed_target_dies_first() {
    let pack = support::pack();
    let grab = |buffs: &[(f64, String)]| {
        buffs
            .iter()
            .find(|(_, k)| k == "ab:devoured")
            .map(|&(t, _)| t)
    };
    let (_, buffs, _) = run_pair(pack, ACFORT, YOKAI, (10., 9.), &[(10, 10)], 20., &[]);
    let at = grab(&buffs).expect("no grab");
    let kill = [(at + 1., true, Poke::Hurt(2.))];
    let (hits, _, died) = run_pair(pack, ACFORT, YOKAI, (10., 9.), &[(10, 10)], at + 12., &kill);
    assert!(died.is_some_and(|t| t < at + 1.1), "{died:?}");
    assert!(
        hits.iter().any(|h| !h.attack && h.time > at + 1.),
        "no FireWeapon shot: {hits:?}"
    );
}

const LRWZRD: &str = "enemy_1429_lrwzrd";
const LRSOUL: &str = "enemy_1428_lrsoul";

// The 8 s laser strikes each target in line every second from 0.2 s and ends with its cast: stunned two
// seconds in, the wizard stops lasering at once. The souls are spent at 0.2 s: stunned before then, it
// fires nothing, keeps its soul and casts again once the 15 s cooldown, restarted at the interrupt, has
// run out.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lrwzrd_beam_ends_with_an_interrupted_cast() {
    let pack = support::pack();
    let laser = |hits: &[Hit]| {
        hits.iter()
            .filter(|h| !h.attack)
            .map(|h| h.time)
            .collect::<Vec<_>>()
    };
    let (hits, _, _) = run_pair(pack, LRWZRD, LRSOUL, (9., 9.), &[(9, 10)], 40., &[]);
    let beams = laser(&hits);
    assert_eq!(beams.len(), 8, "{hits:?}");
    let first = beams[0];
    let cast = first - 0.2;
    let stun = [(first + 2.05, false, Poke::Status(Status::Stun, 1.))];
    let (hits, _, _) = run_pair(pack, LRWZRD, LRSOUL, (9., 9.), &[(9, 10)], 40., &stun);
    assert_eq!(laser(&hits).len(), 3, "{:?}", laser(&hits));
    let early = [(cast + 0.1, false, Poke::Status(Status::Stun, 0.5))];
    let (hits, _, _) = run_pair(pack, LRWZRD, LRSOUL, (9., 9.), &[(9, 10)], 40., &early);
    let beams = laser(&hits);
    let again = cast + 0.1 + 15. + 0.2;
    assert!(
        beams
            .first()
            .is_some_and(|&t| t > again - 0.05 && t < again + 4.05),
        "cast at {cast}: {beams:?}"
    );
}

const XI: &str = "enemy_1517_xi";

// The shield burst is a 15 s cast that strikes 0.3 s before its end. Meanwhile three shields of 2500 each
// take physical and arts damage in turn and let true damage through; when the last one breaks the cast
// ends, and the burst never comes.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn xi_shield_burst_strikes_before_its_end_unless_the_last_shield_breaks() {
    let pack = support::pack();
    let at =
        |buffs: &[(f64, String)], key: &str| buffs.iter().find(|(_, k)| k == key).map(|&(t, _)| t);
    let skill = |hits: &[Hit]| {
        hits.iter()
            .filter(|h| !h.attack)
            .map(|h| h.time)
            .collect::<Vec<_>>()
    };
    let (hits, _, buffs) = run_traced(pack, XI, &[(9, 10)], 60., &[]);
    let up = at(&buffs, "ab:xiShield:c").expect("no shield");
    let gone = buffs
        .iter()
        .find(|(t, k)| k == "-ab:xiShield:c" && *t > up)
        .map(|&(t, _)| t);
    assert!(
        gone.is_some_and(|t| (t - up - 15.).abs() < 0.05),
        "{up} {gone:?}"
    );
    let burst = |hits: &[Hit]| {
        skill(hits)
            .into_iter()
            .filter(|&t| t > up && t < up + 15.5)
            .collect::<Vec<_>>()
    };
    let hits_at = burst(&hits);
    assert!(
        !hits_at.is_empty() && hits_at.iter().all(|&t| (t - up - 14.7).abs() < 0.05),
        "{up} {hits_at:?}"
    );
    // True damage far past the three shields leaves them whole.
    let (hits, _, _) = run_traced(pack, XI, &[(9, 10)], 60., &[(up + 1., Poke::Hurt(0.01))]);
    assert_eq!(burst(&hits), hits_at, "{up}");
    // Arts damage breaking the first two leaves the last: the burst still comes.
    let one = [(up + 1., Poke::Strike(DamageType::Arts, 12000.))];
    let (hits, _, buffs) = run_traced(pack, XI, &[(9, 10)], 60., &one);
    assert!(
        at(&buffs, "-ab:xiShield:b").is_some_and(|t| t < up + 1.1),
        "{buffs:?}"
    );
    assert_eq!(burst(&hits), hits_at, "{up} {buffs:?}");
    // Breaking the last as well ends the cast: no burst, and the shields are gone.
    let two = [
        (up + 1., Poke::Strike(DamageType::Arts, 12000.)),
        (up + 2., Poke::Strike(DamageType::Arts, 12000.)),
    ];
    let (hits, _, buffs) = run_traced(pack, XI, &[(9, 10)], 60., &two);
    assert!(
        at(&buffs, "-ab:xiShield:c").is_some_and(|t| t < up + 2.1),
        "{buffs:?}"
    );
    assert!(burst(&hits).is_empty(), "{up} {:?}", burst(&hits));
}

// Each form casts its cross marks instantly on its first chance to act with an operator on the field:
// they take that attack's place and restart the 4 s interval. The first attack (strike 0.5 s in) lands
// 4 s later than it would, and so does the first after the rebirth (5 s from the killing blow at 10 s).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn xi_marks_take_each_forms_first_attack() {
    let pack = support::pack();
    let (hits, _, _) = run_traced(pack, XI, &[(9, 10)], 25., &[(10., Poke::Hurt(1.))]);
    let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    assert!(
        attacks.first().is_some_and(|&t| t > 4.5 && t < 4.7),
        "{attacks:?}"
    );
    let reborn = attacks.iter().find(|&&t| t > 15.).copied();
    assert!(reborn.is_some_and(|t| t > 19.5 && t < 19.7), "{attacks:?}");
}

/// `run_traced`'s field (act3autochess_m03, the watched enemy pinned at x 9, y 9) without operators: when
/// each further enemy of the watched key appeared, doing each `pokes` entry to the pinned one.
fn births(pack: &Pack, key: &'static str, seconds: f64, pokes: &[(f64, Poke)]) -> Vec<f64> {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({key: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let (mut pinned, mut seen, mut born) = (None, 0, Vec::new());
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        let all: Vec<usize> = (0..b.actors().len())
            .filter(|&i| b.actors()[i].key() == key)
            .collect();
        if pinned.is_none()
            && let Some(&i) = all.first()
        {
            b.actor_mut(i).set_position((9., 9.));
            let mut hold = Buff::new("test:hold", Value::Null);
            hold.persist = true;
            hold.flags = json!({"noMove": true});
            b.actor_mut(i).put(hold);
            pinned = Some(i);
            seen = 1;
        }
        let Some(i) = pinned else { continue };
        born.extend(std::iter::repeat_n(
            b.time(),
            all.len().saturating_sub(seen),
        ));
        seen = seen.max(all.len());
        let now = b.time();
        for &(_, poke) in pokes.iter().filter(|(at, _)| (now - at).abs() < 0.5 / 30.) {
            match poke {
                Poke::Status(status, span) => {
                    b.status(0, i, status, span);
                }
                Poke::Hurt(share) => {
                    let mut hit =
                        crate::support::ordinary_damage(None, DamageType::True, b.actors()[i].max_hp() * share);
                    hit.ignore_select = true;
                    b.deal_damage(i, hit);
                }
                Poke::Heal(share) => {
                    let amount = b.actors()[i].max_hp() * share;
                    b.heal(i, i, amount, false);
                }
                _ => unimplemented!(),
            }
        }
    }
    born
}

const DSDIVI: &str = "enemy_1436_dsdivi";

// The split is cast once, when the HP ratio falls under 0.5: the copy comes as the 1.833333 s cast
// ends. Stunned before then, the cast splits nothing, and it never tries again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dsdivi_splits_as_its_cast_ends_and_not_when_interrupted() {
    let pack = support::pack();
    let born = births(pack, DSDIVI, 8., &[(1., Poke::Hurt(0.6))]);
    assert!(
        born.len() == 1 && (born[0] - 1. - 55. / 30.).abs() < 0.05,
        "{born:?}"
    );
    let stun = [
        (1., Poke::Hurt(0.6)),
        (2., Poke::Status(Status::Stun, 1.)),
        (4., Poke::Hurt(0.1)),
    ];
    let born = births(pack, DSDIVI, 8., &stun);
    assert!(born.is_empty(), "{born:?}");
}

const SHKRBT: &str = "enemy_2135_shkrbt";

/// One `key` walking act3autochess_m04 from (9, 10) to (9, 2), past an operator on (10, 4); `max_hp`
/// overrides its maximum HP.
fn m04_lone(pack: &Pack, key: &'static str, max_hp: Option<f64>) -> Battle {
    m04(pack, key, max_hp, &[(10, 4)])
}

/// `m04_lone` past operators on `tiles`, in deployment order.
fn m04(pack: &Pack, key: &'static str, max_hp: Option<f64>, tiles: &[(i64, i64)]) -> Battle {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = tiles
        .iter()
        .enumerate()
        .map(|(i, &(row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row, "col": col,
                "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["stageId"] = json!("act3autochess_m04");
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}]);
    if let Some(hp) = max_hp {
        spec["enemyOverrides"] = json!({key: {"stats": {"maxHp": hp}}});
    }
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(spec, &data).unwrap()
}

// Hurt by an operator while unblocked, the shkrbt blinks: it disappears for 0.25 s, moves to the tile by
// the attacker and appears for 0.25 s. Meanwhile it is invincible and does not attack; its main attack is
// already ready, so it attacks as the blink ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shkrbt_blinks_through_a_half_second_blink_state() {
    let pack = support::pack();
    let mut b = m04_lone(pack, SHKRBT, None);
    b.content_mut().insert(Watched(SHKRBT));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            let key = b.content().get::<Watched>().unwrap().0;
            if d.source.is_some_and(|s| b.actors()[s].key() == key) {
                let hit = Hit {
                    time: b.time(),
                    target,
                    attack: d.is_attack(),
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    // Coming from the right, past an operator on (10, 4).
    let landing = (5., 10.);
    let hurt = |b: &mut Battle, i: usize| {
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
        hit.ignore_select = true;
        b.deal_damage(i, hit);
    };
    while b.time() < 1. {
        support::step(&mut b).unwrap();
    }
    let i = (0..b.actors().len())
        .find(|&i| b.actors()[i].key() == SHKRBT && b.actors()[i].is_alive())
        .unwrap();
    let start = b.actors()[i].position();
    hurt(&mut b, i);
    let at = b.time();
    assert_eq!(
        b.actors()[i].position(),
        start,
        "it disappears before it moves"
    );
    let mut trace = Vec::new();
    while b.time() < at + 3. {
        support::step(&mut b).unwrap();
        let hp = b.actors()[i].hp();
        hurt(&mut b, i);
        trace.push((
            b.time() - at,
            b.actors()[i].position(),
            hp - b.actors()[i].hp(),
        ));
    }
    for &(t, pos, lost) in &trace {
        // The move falls on the frame the 0.25 s wait ends.
        if t < 0.25 - 1e-6 {
            assert_eq!(pos, start, "{t}");
        } else if t > 0.3 + 1e-6 {
            assert_eq!(pos, landing, "{t}");
        }
        // Invincible through the state.
        assert_eq!(lost == 0., t < 0.5 - 1e-6, "{t} {lost}");
    }
    let hits = b
        .content()
        .get::<Hits>()
        .map_or_else(Vec::new, |hits| hits.0.clone());
    let first = hits.iter().find(|h| h.attack).map(|h| h.time - at);
    // Attack (`attackTiming` event 0.433333) begun as the state ends.
    assert!(
        first.is_some_and(|t| (t - 0.5 - 13. / 30.).abs() < 0.05),
        "{first:?} {hits:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shkrbt_beside_its_attacker_does_not_blink() {
    let mut b = m04_lone(support::pack(), SHKRBT, None);
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    while b.time() < 1. {
        support::step(&mut b).unwrap();
    }
    let i = b.actors().iter().position(|a| a.key() == SHKRBT).unwrap();
    b.actor_mut(i).set_position((5., 10.));
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
    hit.ignore_select = true;
    b.deal_damage(i, hit);
    let hp = b.actors()[i].hp();
    support::step(&mut b).unwrap();
    let hunter = &b.actors()[i];
    assert!(!hunter.buffs().iter().any(|buff| buff.key == "enemy_shkrbt_cooldown"));
    assert!(hp < hunter.max_hp());
    assert_eq!(hunter.tile(), (10, 5));
}

const CROWNS: &str = "enemy_1502_crowns";

// The crowns' blink takes the same 0.5 s, cast while blocked in place of the first melee ready (2.8 s
// interval) once its initial 15 s are over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crowns_blink_holds_the_blink_state_for_half_a_second() {
    let pack = support::pack();
    let (_, blocked, buffs) = run_traced(pack, CROWNS, &[(9, 9)], 18., &[]);
    assert!(blocked > 0.5, "{blocked}");
    let on = buffs.iter().find(|(_, k)| k == "ab:blink").map(|&(t, _)| t);
    let off = buffs
        .iter()
        .find(|(_, k)| k == "-ab:blink")
        .map(|&(t, _)| t);
    let (Some(on), Some(off)) = (on, off) else {
        panic!("{buffs:?}")
    };
    assert!(
        on > 15. - 1e-6 && on < 15. + 2.8 && (off - on - 0.5).abs() < 0.05,
        "{buffs:?}"
    );
}

const XDPENG_2: &str = "enemy_10141_xdpeng_2";

/// enemy_10141_xdpeng_2 on m04, pushed by the operator at 2 s and, given `stun`, stunned that long after its
/// unbalance ends. Returns when the unbalance ends and when the speed mode's ab:noEgg arrives.
fn xdpeng_switch(pack: &Pack, stun: Option<(f64, f64)>) -> (f64, Option<f64>) {
    let mut b = m04_lone(pack, XDPENG_2, Some(1e7));
    while b.time() < 2. {
        support::step(&mut b).unwrap();
    }
    let i = (0..b.actors().len())
        .find(|&i| b.actors()[i].key() == XDPENG_2 && b.actors()[i].is_alive())
        .unwrap();
    b.push_enemy(0, i, 3., simcore_engine::engine::PushDirection::Away, false);
    while b.actors()[i].is_unbalanced() {
        support::step(&mut b).unwrap();
    }
    let ends = b.time();
    let mut stunned = false;
    while b.time() < ends + 4. {
        support::step(&mut b).unwrap();
        if let Some((after, span)) = stun
            && !stunned
            && b.time() >= ends + after - 1e-9
        {
            b.status(0, i, Status::Stun, span);
            stunned = true;
        }
        if b.actors()[i]
            .buffs()
            .iter()
            .any(|buff| buff.key == "ab:noEgg")
        {
            return (ends, Some(b.time()));
        }
    }
    (ends, None)
}

// The switch is cast as the unbalance ends; the speed form begins as the 1.666667 s cast ends, and
// also when a stun cuts it short.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn xdpeng_2_switches_as_its_switch_cast_ends_after_the_unbalance() {
    let pack = support::pack();
    let (ends, egg) = xdpeng_switch(pack, None);
    assert!(
        egg.is_some_and(|t| (t - ends - 50. / 30.).abs() < 0.1),
        "{ends} {egg:?}"
    );
    let (ends, egg) = xdpeng_switch(pack, Some((0.5, 3.)));
    assert!(
        egg.is_some_and(|t| (t - ends - 0.5).abs() < 0.07),
        "{ends} {egg:?}"
    );
}

// The penguin's switch is not held back by silence. It ends the palsy's current freeze, but the palsy
// stacks themselves stay on the penguin through the switch.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn xdpeng_2_switch_keeps_its_palsy_stacks_and_ignores_silence() {
    let pack = support::pack();
    let mut b = m04_lone(pack, XDPENG_2, Some(1e7));
    while b.time() < 2. {
        support::step(&mut b).unwrap();
    }
    let i = (0..b.actors().len())
        .find(|&i| b.actors()[i].key() == XDPENG_2 && b.actors()[i].is_alive())
        .unwrap();
    b.push_enemy(0, i, 3., simcore_engine::engine::PushDirection::Away, false);
    let mut ends = b.time();
    b.apply_palsy(Some(0), i, 3);
    b.status(0, i, Status::Silence, 30.);
    let stacks = |b: &Battle| {
        b.actors()[i]
            .buffs()
            .iter()
            .find(|x| x.key == "palsy")
            .map_or(0, |x| x.stacks)
    };
    let before = stacks(&b);
    assert!(before > 0, "no palsy");
    let mut egg = None;
    while b.time() < ends + 4. && egg.is_none() {
        support::step(&mut b).unwrap();
        if b.actors()[i].is_unbalanced() {
            ends = b.time();
        }
        if b.actors()[i]
            .buffs()
            .iter()
            .any(|buff| buff.key == "ab:noEgg")
        {
            egg = Some(b.time());
        }
    }
    assert!(
        egg.is_some_and(|t| (t - ends - 50. / 30.).abs() < 0.1),
        "{ends} {egg:?}"
    );
    assert!(
        stacks(&b) > 0,
        "the switch took the palsy stacks ({before} before)"
    );
}

const RKMBST_2: &str = "enemy_10127_rkmbst_2";

// The M0 form's shield takes only physical damage from a marked source, which no unit of this season is:
// its hits all reach its HP. Unmarked sources' physical and arts damage is halved, true damage is taken
// in full.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rkmbst_2_m0_has_no_shield_for_this_season() {
    let pack = support::pack();
    let mut b = m04_lone(pack, RKMBST_2, None);
    while b.time() < 1. {
        support::step(&mut b).unwrap();
    }
    let i = (0..b.actors().len())
        .find(|&i| b.actors()[i].key() == RKMBST_2 && b.actors()[i].is_alive())
        .unwrap();
    let lost = |kind: DamageType, b: &mut Battle| {
        let before = b.actors()[i].hp();
        let mut hit = crate::support::ordinary_damage(None, kind, 100.);
        hit.ignore_select = true;
        hit.def_ignore_pct = 1.;
        hit.res_ignore_pct = 1.;
        b.deal_damage(i, hit);
        before - b.actors()[i].hp()
    };
    let (phys, arts, real) = (
        lost(DamageType::Phys, &mut b),
        lost(DamageType::Arts, &mut b),
        lost(DamageType::True, &mut b),
    );
    assert!((real - 100.).abs() < 1e-6, "true {real}");
    assert!(
        (phys - 50.).abs() < 1e-6 && (arts - 50.).abs() < 1e-6,
        "physical {phys} arts {arts}"
    );
}

// The vtsk casts Appear in place of its first attack, as its 1.333 s birth ends. The clip is squeezed
// into the 5 s attack interval; its projectile reaches the unit of most HP 0.8 s in and strikes 8 times,
// every 0.5333 s from then. MultiCombat's initial 10 s run on through the cast but end during the melee
// begun after Appear, so it is cast as that interval ends, 10 s after Appear began, and strikes 3.033 s
// later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vtsk_appear_is_a_cast_on_its_own_timer() {
    let pack = support::pack();
    let (hits, _) = run(pack, VTSK, &[(10, 10)], 12.);
    let strikes: Vec<f64> = hits.iter().filter(|h| !h.attack).map(|h| h.time).collect();
    assert_eq!(strikes.len(), 8, "{hits:?}");
    let start = strikes[0] - (0.8 + 0.5333);
    assert!(
        (start - 1.333).abs() < 0.1,
        "Appear cast at {start}: {hits:?}"
    );
    for (k, t) in strikes.iter().enumerate() {
        assert!(
            (t - start - 0.8 - 0.5333 * (k + 1) as f64).abs() < 0.04,
            "{strikes:?}"
        );
    }
    let attack = hits.iter().find(|h| h.attack).expect("no attack").time;
    assert!(
        attack > start + 5.,
        "attack {} s into Appear: {hits:?}",
        attack - start
    );
    let (hits, _) = run(pack, VTSK, &[(9, 9)], 20.);
    let multi = hits
        .iter()
        .find(|h| !h.attack && h.time > 8.)
        .expect("no MultiCombat")
        .time;
    assert!(
        (multi - 92. / 30. - start - 10.).abs() < 0.1,
        "MultiCombat strikes at {multi}: {hits:?}"
    );
    let melee = hits
        .iter()
        .filter(|h| h.attack && h.time > multi - 91. / 30. && h.time < multi + 0.3)
        .count();
    assert_eq!(melee, 0, "a melee with the MultiCombat: {hits:?}");
}

/// A run on act3autochess_m04's lower gate (route [9,10]→[9,2]) with tank operators on `tiles` and `key`'s
/// stats patched by `stats` (its maxHp is 1e7): after each step `look` sees the battle and the enemy while
/// it is alive. Returns the enemy's damage events.
fn watch(
    pack: &Pack,
    key: &'static str,
    tiles: &[(i64, i64)],
    stats: Value,
    seconds: f64,
    look: impl FnMut(&mut Battle, usize),
) -> Vec<Hit> {
    let mut patch = json!({"maxHp": 1e7});
    for (k, v) in stats.as_object().into_iter().flatten() {
        patch[k] = v.clone();
    }
    watch_overridden(pack, key, tiles, json!({"stats": patch}), seconds, look)
}

fn watch_overridden(
    pack: &Pack,
    key: &'static str,
    tiles: &[(i64, i64)],
    overrides: Value,
    seconds: f64,
    mut look: impl FnMut(&mut Battle, usize),
) -> Vec<Hit> {
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["timeLimit"] = json!(seconds.max(90.));
    spec["players"][0]["units"] = tiles
        .iter()
        .enumerate()
        .map(|(i, &(row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row,
                "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({key: overrides});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.content_mut().insert(Watched(key));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            let key = b.content().get::<Watched>().unwrap().0;
            if d.source.is_some_and(|s| b.actors()[s].key() == key) {
                let hit = Hit {
                    time: b.time(),
                    target,
                    attack: d.is_attack(),
                };
                b.content_mut().get_or_default::<Hits>().0.push(hit);
            }
        });
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        if let Some(i) =
            (0..b.actors().len()).find(|&i| b.actors()[i].key() == key && b.actors()[i].is_alive())
        {
            look(&mut b, i);
        }
    }
    b.content_mut().get_or_default::<Hits>().0.clone()
}

const HARCHN: &str = "enemy_1133_harchn";

// The summon (first after 5 s, cooldown 5 s) takes the place of a ready main attack. The token comes
// 0.566667 s into the 1 s cast, and the next cooldown starts as the cast ends: tokens come 5 + 0.566667 s
// after the spawn and every 1 + 5 s after that.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn harchn_summons_at_the_event_of_its_cast() {
    let pack = support::pack();
    let mut seen: Vec<usize> = Vec::new();
    let mut born: Vec<f64> = Vec::new();
    watch(
        pack,
        HARCHN,
        &[],
        json!({"moveSpeed": 0.05}),
        20.,
        |b, _| {
            for j in 0..b.actors().len() {
                if b.actors()[j].key() == "enemy_1137_plasm" && !seen.contains(&j) {
                    seen.push(j);
                    born.push(b.time());
                }
            }
        },
    );
    assert!(born.len() >= 3, "{born:?}");
    assert!((born[0] - 5.567).abs() < 0.07, "{born:?}");
    for pair in born.windows(2) {
        assert!((pair[1] - pair[0] - 6.).abs() < 0.07, "{born:?}");
    }
}

const HLCHGR: &str = "enemy_10087_hlchgr";

// The swordsman tries to enhance itself every 6 s from birth. Each 1 s cast disarms it, adds a stack
// 0.333 s in and takes 1 of its 5 SP, which never recover, so it casts five times. A stun 0.1 s
// into the first cast interrupts it before its stack, and the SP stays spent.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hlchgr_casts_forever_enhance_on_its_five_sp() {
    let pack = support::pack();
    let run = |stun: bool| {
        let (mut casts, mut stacks, mut was) = (Vec::new(), Vec::new(), (false, 0));
        watch(
            pack,
            HLCHGR,
            &[(10, 8)],
            json!({"moveSpeed": 0.05}),
            70.,
            |b, i| {
                if stun && (b.time() - 6.1).abs() < 0.5 / 30. {
                    b.status(0, i, Status::Stun, 0.5);
                }
                let e = &b.actors()[i];
                let now = (
                    e.buffs().iter().any(|buff| buff.key == "ab:enhanceCast"),
                    e.buffs()
                        .iter()
                        .find(|buff| buff.key == "ab:enhance")
                        .map_or(0, |buff| buff.stacks),
                );
                if now.0 && !was.0 {
                    casts.push(b.time());
                }
                if now.1 > was.1 {
                    stacks.push(b.time());
                }
                was = now;
            },
        );
        (casts, stacks)
    };
    let (casts, stacks) = run(false);
    assert_eq!(casts.len(), 5, "{casts:?}");
    assert_eq!(stacks.len(), 5, "{stacks:?}");
    for (k, (&cast, &stack)) in casts.iter().zip(&stacks).enumerate() {
        assert!((cast - 6. * (k + 1) as f64).abs() < 0.07, "{casts:?}");
        assert!((stack - cast - 0.333).abs() < 0.05, "{casts:?} {stacks:?}");
    }
    let (casts, stacks) = run(true);
    assert_eq!((casts.len(), stacks.len()), (5, 4), "{casts:?} {stacks:?}");
    assert!(stacks[0] > 12., "{stacks:?}");
}

const ACEEL: &str = "enemy_9037_aceel";

// Every 0.1 s an unblocked eel that is not in melee and has no shield starts its shield skill: a 1.667 s
// cast that puts the shield on 0.867 s in. An eel walking free stands for the cast 0.1 s after its spawn
// and is shielded only 0.967 s in.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aceel_casts_shield_gen_for_its_shield() {
    let pack = support::pack();
    let mut trail: Vec<(f64, (f64, f64))> = Vec::new();
    let mut shielded = None;
    watch(pack, ACEEL, &[], json!({}), 4., |b, i| {
        let e = &b.actors()[i];
        trail.push((b.time(), e.position()));
        if shielded.is_none() && e.buffs().iter().any(|buff| buff.key == "reg:shield") {
            shielded = Some(b.time());
        }
    });
    let shielded = shielded.expect("never shielded");
    assert!((shielded - 0.967).abs() < 0.05, "shielded at {shielded}");
    let still: Vec<f64> = trail
        .windows(2)
        .filter(|w| w[0].1 == w[1].1)
        .map(|w| w[1].0)
        .collect();
    let first = still
        .windows(2)
        .take_while(|w| (w[1] - w[0] - 1. / 30.).abs() < 1e-6)
        .count()
        + 1;
    assert!(
        still[0] < 0.2 && (51..=53).contains(&first),
        "{first} still from {still:?}"
    );
}

// The discharge (first after 24 s, a 2.933333 s cast that strikes at 2.433333 s) fixes its timing at the
// slow the cast begins with. A slow put on 1 s into the cast leaves its hit where it was.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aceel_discharge_keeps_the_timing_it_began_with() {
    let pack = support::pack();
    let run = |pokes: &[(f64, Poke)]| {
        let (hits, _, _) = run_traced(pack, ACEEL, &[(9, 9)], 40., pokes);
        // The basic attack's arts hit comes with an ep hit of its own; the Discharge comes alone.
        let alone = |h: &&Hit| {
            !h.attack
                && !hits
                    .iter()
                    .any(|o| o.attack && (o.time - h.time).abs() < 1e-6)
        };
        hits.iter()
            .find(alone)
            .unwrap_or_else(|| panic!("no Discharge in {hits:?}"))
            .time
    };
    let plain = run(&[]);
    let start = plain - 2.433333;
    let late = run(&[(start + 1., Poke::Slow(-0.5))]);
    assert!(
        (late - plain).abs() < 0.04,
        "slowed mid-cast {late} vs {plain}"
    );
}

// The discharge strikes the units in reach as the cast began. An operator brought next to the eel a
// second into the cast is not struck.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aceel_discharge_strikes_the_units_in_reach_as_it_began() {
    let pack = support::pack();
    let tiles = [(9, 8), (9, 3)];
    // Too weak for a neural burst, which would stun the blocker and let the eel go before its discharge.
    let weak = json!({"atk": 10});
    let discharges = |hits: &[Hit]| -> Vec<(f64, usize)> {
        // Its arts and its neural damage come as two hits.
        let mut struck: Vec<(f64, usize)> = hits.iter()
            .filter(|h| {
                !h.attack
                    && !hits
                        .iter()
                        .any(|o| o.attack && (o.time - h.time).abs() < 1e-6)
            })
            .map(|h| (h.time, h.target))
            .collect();
        struck.dedup();
        struck
    };
    let plain = discharges(&watch(pack, ACEEL, &tiles, weak.clone(), 40., |_, _| {}));
    let (first, target) = *plain.first().expect("no Discharge");
    assert_eq!(target, 0, "{plain:?}");
    let bring = first - 2.433333 + 1.;
    let hits = watch(pack, ACEEL, &tiles, weak.clone(), first + 0.5, |b, i| {
        if (b.time() - bring).abs() < 0.5 / 30. {
            let (x, y) = b.actors()[i].position();
            b.actor_mut(1).set_position((x, y - 0.3));
        }
    });
    let late: Vec<_> = discharges(&hits)
        .into_iter()
        .filter(|&(t, _)| (t - first).abs() < 1e-6)
        .collect();
    assert_eq!(late, vec![(first, 0)], "{hits:?}");
}

// The operator with the highest attack is picked 0.4 s into the cast, as it takes effect. One that
// outgrows the first pick 0.2 s in takes the weakening.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lfkght_weakens_the_strongest_operator_as_its_cast_takes_effect() {
    let pack = support::pack();
    let tiles = [(9, 8), (9, 6)];
    let weakened = |b: &Battle| {
        (0..2).find(|&j| {
            b.actors()[j]
                .buffs()
                .iter()
                .any(|buff| buff.key == "reg:weaken")
        })
    };
    let arm = |b: &mut Battle, j: usize, mul: f64| {
        b.actor_mut(j).remove("test:tank");
        let mut buff = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": mul}));
        buff.persist = true;
        b.actor_mut(j).put(buff);
    };
    let mut first = None;
    watch(pack, "enemy_1104_lfkght", &tiles, json!({}), 40., |b, _| {
        if b.time() < 1.5 / 30. {
            arm(b, 0, 1.);
        }
        if first.is_none()
            && let Some(j) = weakened(b)
        {
            first = Some((b.time(), j));
        }
    });
    let (at, j) = first.expect("nobody weakened");
    assert_eq!(j, 0);
    let swap = at - 0.2;
    let mut second = None;
    watch(
        pack,
        "enemy_1104_lfkght",
        &tiles,
        json!({}),
        at + 0.5,
        |b, _| {
            if b.time() < 1.5 / 30. {
                arm(b, 0, 1.);
            }
            if (b.time() - swap).abs() < 0.5 / 30. {
                arm(b, 1, 10.);
            }
            if second.is_none()
                && let Some(j) = weakened(b)
            {
                second = Some((b.time(), j));
            }
        },
    );
    let (later, j) = second.expect("nobody weakened");
    assert!((later - at).abs() < 1e-6 && j == 1, "{later} {j}");
}

const SKZJXD: &str = "enemy_2085_skzjxd";

// skzjxd starts shielded, facing left. Every 0.3 s it switches to its back form if it moves away from its
// face, then turns toward the side with more operators. With an operator behind it on its walk left, it
// turns right at 0.3 s and switches at 0.6 s. The back form shows off every 30 s from the switch,
// a 3.833 s cast stood for 117 frames. Moving the operator ahead of it turns it left again, which switches it back
// and ends the show.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skzjxd_shows_off_every_thirty_seconds_with_its_back_to_the_road() {
    let pack = support::pack();
    let run = |swap: Option<f64>| {
        let mut trail: Vec<(f64, (f64, f64))> = Vec::new();
        watch(
            pack,
            SKZJXD,
            &[(10, 10)],
            json!({"moveSpeed": 0.1}),
            66.,
            |b, i| {
                let (x, y) = b.actors()[i].position();
                if b.time() < 0.25 {
                    b.actor_mut(0).set_position((x + 1., y - 1.)); // a column behind it
                }
                if swap.is_some_and(|t| (b.time() - t).abs() < 0.5 / 30.) {
                    b.actor_mut(0).set_position((x - 1., y - 1.));
                }
                trail.push((b.time(), b.actors()[i].position()));
            },
        );
        // Each stand: its first still frame and its length in frames.
        let mut stands: Vec<(f64, usize)> = Vec::new();
        for w in trail.windows(2).filter(|w| w[1].0 > 2.) {
            if w[0].1 == w[1].1 {
                match stands.last_mut() {
                    Some((start, n)) if (*start + *n as f64 / 30. - w[1].0).abs() < 1e-6 => *n += 1,
                    _ => stands.push((w[1].0, 1)),
                }
            }
        }
        stands
    };
    let stands = run(None);
    assert_eq!(stands.len(), 2, "{stands:?}");
    for (k, &(start, n)) in stands.iter().enumerate() {
        assert!(
            (start - (0.6 + 30. * (k + 1) as f64)).abs() < 0.07 && n == 117,
            "{stands:?}"
        );
    }
    let stands = run(Some(32.));
    assert!(
        stands[0].1 < 60 && stands[0].0 + stands[0].1 as f64 / 30. < 33.,
        "{stands:?}"
    );
}

const WLFMSTER: &str = "enemy_1535_wlfmster";

// The wolf's call (cooldown 40 s, first ready after 5 s) runs its timer in the second form only and
// then takes the place of a ready main attack: it stands for 5.5 s. Killed at 1 s (true damage of
// twice its HP, bypassing the physical and Arts reduction), the wolf is reborn 40 s later, and 5 s
// into the second form its attacks on its blocker stop for the cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wlfmster_calls_the_wild_in_its_second_form() {
    let pack = support::pack();
    let (hits, _, _) = run_traced(pack, WLFMSTER, &[(9, 9)], 70., &[(1., Poke::Hurt(2.))]);
    let attacks: Vec<f64> = hits
        .iter()
        .filter(|h| h.attack && h.target == 0 && h.time > 41.)
        .map(|h| h.time)
        .collect();
    let gaps: Vec<f64> = attacks.windows(2).map(|w| w[1] - w[0]).collect();
    let long: Vec<usize> = (0..gaps.len()).filter(|&k| gaps[k] > 5.5).collect();
    // One cast in the 29 s of the second form seen, from the first ready attack 5 s in (about 46 s).
    assert_eq!(long.len(), 1, "{attacks:?}");
    let (before, after) = (attacks[long[0]], attacks[long[0] + 1]);
    assert!(
        before > 41. && before < 46.1 && after > 46. + 5.5,
        "{attacks:?}"
    );
}

// The top starts spinning after 10 s with a 0.467 s cast and stops 60 s later with a 0.5 s one: each is a
// stand of 17 frames, disarmed throughout.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ymgtop_stands_disarmed_as_it_starts_and_stops_spinning() {
    let pack = support::pack();
    let mut trail: Vec<(f64, (f64, f64))> = Vec::new();
    let mut disarmed: Vec<f64> = Vec::new();
    watch(
        pack,
        YMGTOP,
        &[],
        json!({"moveSpeed": 0.05}),
        75.,
        |b, i| {
            let e = &b.actors()[i];
            trail.push((b.time(), e.position()));
            if e.buffs().iter().any(|buff| buff.key == "ab:ymgtopModeAnim") {
                disarmed.push(b.time());
            }
        },
    );
    let mut stands: Vec<(f64, usize)> = Vec::new();
    for w in trail.windows(2).filter(|w| w[1].0 > 1.) {
        if w[0].1 == w[1].1 {
            match stands.last_mut() {
                Some((start, n)) if (*start + *n as f64 / 30. - w[1].0).abs() < 1e-6 => *n += 1,
                _ => stands.push((w[1].0, 1)),
            }
        }
    }
    assert_eq!(stands.len(), 2, "{stands:?}");
    assert!(
        (stands[0].0 - 10.).abs() < 0.1 && stands[0].1 == 17,
        "{stands:?}"
    );
    assert!(
        (stands[1].0 - 70.).abs() < 0.1 && stands[1].1 == 17,
        "{stands:?}"
    );
    let begin = disarmed
        .iter()
        .filter(|&&t| (10. - 1e-6..10.5).contains(&t))
        .count();
    let end = disarmed
        .iter()
        .filter(|&&t| (70. - 1e-6..70.6).contains(&t))
        .count();
    // The first pause begins in the attack turn, before the kit's tick runs its cast that frame: 14 frames (0.466667 s);
    // the last begins in the tick, after it: 15.
    assert!(
        begin == 14 && end == 15 && disarmed.len() == 29,
        "{disarmed:?}"
    );
}

const MOUSEK: &str = "enemy_1509_mousek";

// The king's mark is cast once, in place of the first ready attack 1 s or more after the spawn with a
// target on the field: 2.333 s with no damage. Pinned beside its blocker and the stage crate, the king's
// first attack lands and the next is lost to the mark; every later one keeps the 3.4 s interval.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mousek_marks_once_in_place_of_an_attack() {
    let pack = support::pack();
    let (hits, _) = run(pack, MOUSEK, &[(9, 9)], 19.);
    let attacks: Vec<f64> = hits.iter().filter(|h| h.attack).map(|h| h.time).collect();
    let gaps: Vec<f64> = attacks.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        attacks.len() >= 4 && gaps[0] > 2. * 3.4 - 0.1,
        "{attacks:?}"
    );
    assert!(
        gaps[1..].iter().all(|g| (g - 3.4).abs() < 0.1),
        "{attacks:?}"
    );
}

// The switch to spinning takes the place of a ready main attack. Blocked, the top strikes every 1.5 s,
// 0.567 s into each attack: the one hitting at 9.6 s began at 9.033 s, so the initial 10 s run out
// mid-attack and the switch waits for the next ready frame, 10.533 s. The first spin pulse comes 1 s
// after the switch.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ymgtop_switches_on_a_frame_its_attack_is_ready() {
    let pack = support::pack();
    let (hits, _) = run(pack, YMGTOP, &[(9, 9)], 14.);
    let pulse = hits.iter().find(|h| !h.attack).expect("never spun").time;
    let last = hits
        .iter()
        .filter(|h| h.attack && h.time < pulse)
        .map(|h| h.time)
        .fold(0., f64::max);
    assert!((last - 287. / 30.).abs() < 1e-6, "{hits:?}");
    assert!(
        (pulse - 1. - (last - 0.567 + 1.5)).abs() < 0.02,
        "first pulse at {pulse}: {hits:?}"
    );
}

const CHGHMR: &str = "enemy_1406_chghmr";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_hammers_heavy_strike_goes_on_under_silence_and_slows_with_it() {
    let pack = support::pack();
    let first = |pokes: &[(f64, Poke)]| run_traced(pack, CHGHMR, &[(9, 9)], 16., pokes).0[0].time;
    let strike = first(&[]);
    assert!((1.9..2.4).contains(&strike), "{strike}");
    let begun = strike - 1.9;
    assert_eq!(first(&[(begun + 1., Poke::Status(Status::Silence, 5.))]), strike);
    let stunned = first(&[(begun + 1., Poke::Status(Status::Stun, 0.5))]);
    assert!(stunned > strike + 1., "{stunned}");
    let stun = (begun + 1., Poke::Status(Status::Stun, 9.));
    let (plain, slowed) = (first(&[stun]), first(&[stun, (begun + 2., Poke::Slow(-0.4))]));
    assert!((slowed - plain - (1.9 / 0.6 - 1.9)).abs() < 0.08, "{plain} {slowed}");
}

const WINTUN: &str = "enemy_10044_wintun";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_barrel_carrier_sets_its_barrel_off_as_a_skill() {
    let pack = support::pack();
    let (hits, _, buffs) = run_traced(pack, WINTUN, &[(9, 9)], 20., &[]);
    let at = |key: &str| buffs.iter().find(|(_, k)| k == key).map_or(f64::NAN, |&(t, _)| t);
    let (attacks, skills) = attacks_and_skills(&hits);
    assert_eq!(skills.len(), 1, "{hits:?}");
    // The 44/30 s clip ends before the next attack begins.
    assert!(attacks[0] - skills[0] > 44. / 30. - 0.7, "{hits:?}");
    assert!((at("ab:barrelZone") - skills[0]).abs() < 0.05, "{buffs:?}");
    assert!((at("-ab:barrelZone") - skills[0] - 10.).abs() < 0.08, "{buffs:?}");
    let mut b = m04(pack, WINTUN, Some(1e7), &[(9, 8)]);
    let of = |b: &Battle, i: usize, key: &str| b.actors()[i].buffs().iter().any(|v| v.key == key);
    let mut i = None;
    let (mut blocked, mut zone) = (f64::NAN, f64::NAN);
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    while zone.is_nan() && b.time() < 15. {
        support::step(&mut b).unwrap();
        if i.is_none() {
            i = b.actors().iter().position(|a| a.key() == WINTUN);
            i.iter().for_each(|&i| { b.status(0, i, Status::Silence, 6.); });
        }
        let Some(i) = i else { continue };
        if blocked.is_nan() && b.actors()[i].blocker().is_some() {
            blocked = b.time();
        }
        if of(&b, i, "ab:barrelZone") {
            zone = b.time();
        }
    }
    assert!(blocked < 3. && zone > 6., "{blocked} {zone}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn xi_reborn_shoots_two_or_twice() {
    let pack = support::pack();
    let volley = |tiles: &[(i64, i64)]| {
        let (hits, _, _) = run_traced(pack, XI, tiles, 25., &[(10., Poke::Hurt(1.))]);
        let shots: Vec<_> = hits.into_iter().filter(|h| h.attack && h.time > 15.).collect();
        let first = shots[0].time;
        let mut hit: Vec<usize> = shots.iter().filter(|h| h.time < first + 1.).map(|h| h.target).collect();
        hit.sort_unstable();
        hit
    };
    assert_eq!(volley(&[(9, 10)]), [0, 0]);
    assert_eq!(volley(&[(9, 10), (10, 10)]), [0, 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_blink_runs_past_a_checkpoint() {
    let (mut b, i) = blink_route(json!([
        {"type": "MOVE", "pos": [9, 9]}, {"type": "WAIT", "time": 3}, {"type": "MOVE", "pos": [9, 8]}
    ]));
    b.blink_enemy_forward(i, 1.25).unwrap();
    let mut x = b.actors()[i].position().0;
    assert!((x - 8.25).abs() < 1e-6, "{x}");
    for _ in 0..5 {
        support::step(&mut b).unwrap();
        let now = b.actors()[i].position().0;
        assert!(now < x, "{now} after {x}");
        x = now;
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blink_stopping_before_disappearance_keeps_the_original_cursor() {
    let (b, i) = blink_route(json!([
        {"type": "MOVE", "pos": [9, 9]}, {"type": "MOVE", "pos": [9, 8]},
        {"type": "DISAPPEAR"}, {"type":"APPEAR", "pos":[9, 5]}
    ]));
    let (landing, cursor) = b.blink_forward_target(i, 2.).unwrap();
    assert_eq!(landing, (8., 9.));
    assert_eq!(cursor, b.blink_forward_target(i, 0.1).unwrap().1);
}

fn blink_route(checkpoints: Value) -> (Battle, usize) {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([]);
    spec["routes"] = json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2],
        "checkpoints": checkpoints}]);
    spec["stageId"] = json!("act3autochess_m04");
    spec["spawns"] = json!([{"time": 0, "enemyKey": CROWNS, "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut data = support::pack().resolve(spec).unwrap();
    data["effect"] = support::pack().effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    for _ in 0..3 {
        support::step(&mut b).unwrap();
    }
    let i = b.actors().iter().position(|a| a.key() == CROWNS).unwrap();
    b.actor_mut(i).set_position((9.5, 9.));
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wdrrl_2_loses_a_first_blow_cut_short() {
    let pack = support::pack();
    let tiles = [(9, 10), (10, 10), (10, 11)];
    let (hits, _) = run(pack, "enemy_1320_wdrrl_2", &tiles, 30.);
    let first = hits.iter().find(|h| h.attack).expect("no attack").time;
    let (hits, _) = run_stunned(pack, "enemy_1320_wdrrl_2", &tiles, 30., Some((first - 0.3, 0.5)));
    assert!(hits.iter().any(|h| h.attack), "{hits:?}");
    assert!(hits.iter().all(|h| h.attack && h.time > first), "{hits:?}");
}

// Flame waits out the full 4 s cast, then disarms for 3 s. The three sprays come at 0.6, 1.6 and 2.6 s.
// A channel cut short is disarmed all the same, and the next one is whole.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn winbom_sprays_in_whole_channels() {
    let pack = support::pack();
    let gaps = |key: &'static str, stun: (f64, f64)| -> Vec<f64> {
        let (hits, _) = run_stunned(pack, key, &[(9, 9)], 18., Some(stun));
        let times = hits.iter().filter(|h| h.attack && h.time > stun.0).map(|h| h.time);
        times.scan(stun.0, |last, t| Some(t - std::mem::replace(last, t))).collect()
    };
    let close = |found: &[f64], wanted: &[f64]| {
        assert!(found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.11) && found.len() >= wanted.len(), "{found:?}");
    };
    // Stunned for longer than any pause, it plays the opening once free.
    let free = gaps("enemy_1385_winbom", (2., 5.));
    close(&free, &[5.6, 1., 1., 5., 1., 1.]);
    close(&gaps("enemy_1385_winbom_2", (2., 5.)), &[5.6, 1., 1., 5., 1., 1.]);
    // Stunned between the second spray and the third.
    let second = 2. + free[0] + free[1];
    let (hits, _, _) = run_traced(pack, "enemy_1385_winbom", &[(9, 9)], 22.,
        &[(2., Poke::Status(Status::Stun, 5.)), (second + 0.5, Poke::Status(Status::Stun, 0.5))]);
    let times: Vec<_> = hits.iter().map(|h| h.time).filter(|&t| t > second + 0.5).collect();
    close(&[times[0] - second - 0.5, times[1] - times[0], times[2] - times[1]], &[3.6, 1., 1.]);
    close(&[times[3] - times[2]], &[5.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dsdivi_splits_at_a_healing_below_half() {
    let pokes = [(1., Poke::Status(Status::Stun, 1.)), (1.5, Poke::Hurt(0.7)), (3., Poke::Heal(0.05))];
    let born = births(support::pack(), DSDIVI, 8., &pokes);
    assert!(born.len() == 1 && (born[0] - 3. - 55. / 30.).abs() < 0.05, "{born:?}");
}

const STMGUN: &str = "enemy_1273_stmgun_2";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_cannon_shell_that_finds_nobody_is_not_spent() {
    let shells = |hits: &[Hit]| -> Vec<f64> { hits.iter().filter(|h| !h.attack).map(|h| h.time).collect() };
    let pack = support::pack();
    let plain = shells(&watch(pack, STMGUN, &[(9, 7)], json!({}), 22., |_, _| {}));
    let gone = plain[3] - 0.45..plain[3] - 0.15;
    let hits = watch(pack, STMGUN, &[(9, 7)], json!({}), 22., move |b, _| {
        let away = gone.contains(&b.time());
        let mut buff = Buff::new("test:away", Value::Null);
        buff.flags = json!({"untargetable": true});
        buff.persist = true;
        b.actor_mut(0).remove("test:away");
        if away {
            b.actor_mut(0).put(buff);
        }
    });
    let hits = shells(&hits);
    assert_eq!((plain.len(), hits.len()), (10, 10), "{plain:?} {hits:?}");
    assert!((hits[9] - plain[9] - 0.5).abs() < 0.05, "{plain:?} {hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_cannon_shell_takes_the_more_hated_of_the_unhurt() {
    let hits = watch(support::pack(), STMGUN, &[(9, 7), (9, 8)], json!({}), 22., |b, _| {
        for i in 0..2 {
            b.actor_mut(i).set_full();
        }
    });
    let shells: Vec<_> = hits.iter().filter(|h| !h.attack).map(|h| h.target).collect();
    assert_eq!(shells, [1; 10]);
}
