// The 直击 shooters, which fire along their own row and column: enemy_1404_msnip (重弩突袭者),
// enemy_1403_gunsho_2 (速射劲弩手) and enemy_1409_bdguad_2 (马特奥的近卫).
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff};

const KEY: &str = "enemy_1404_msnip";
const GUNSHO: &str = "enemy_1403_gunsho_2";
const BDGUAD: &str = "enemy_1409_bdguad_2";

#[derive(Debug, Default)]
struct Bolts(Vec<(f64, usize)>);

#[derive(Debug)]
struct Shooter(&'static str);

fn bolt_targets(pack: &Pack, tiles: &[(i64, i64)]) -> Vec<usize> {
    shots(pack, KEY, tiles)
        .into_iter()
        .map(|(_, t)| t)
        .collect()
}

/// The operators stand on the given (row, col) tiles in deployment order. One `key` spawns and is pinned at
/// row 9, col 9. Returns the time and ally of each skill hit (not its melee attack) in the first 30 seconds.
fn shots(pack: &Pack, key: &'static str, tiles: &[(i64, i64)]) -> Vec<(f64, usize)> {
    run(pack, key, tiles).0
}

/// `shots`, and the share of the steps after pinning in which the shooter was blocked.
fn run(pack: &Pack, key: &'static str, tiles: &[(i64, i64)]) -> (Vec<(f64, usize)>, f64) {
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
    b.content_mut().insert(Shooter(key));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b: &mut Battle, target, d, _| {
            let key = b.content().get::<Shooter>().unwrap().0;
            if !d.is_attack && d.source.is_some_and(|s| b.actors()[s].key() == key) {
                let time = b.time();
                b.content_mut()
                    .get_or_default::<Bolts>()
                    .0
                    .push((time, target));
            }
        });
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e7, "atkMul": 0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    let mut pinned = false;
    let (mut steps, mut blocked) = (0, 0);
    while b.time() < 30. && b.result.is_none() {
        support::step(&mut b).unwrap();
        if pinned {
            let i = (0..b.actors().len())
                .find(|&i| b.actors()[i].key() == key)
                .unwrap();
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
            pinned = true;
        }
    }
    assert!(pinned, "the {key} never spawned");
    let hits = b
        .content()
        .get::<Bolts>()
        .map_or_else(Vec::new, |bolts| bolts.0.clone());
    (hits, blocked as f64 / steps.max(1) as f64)
}

// The cross covers the shooter's whole tile row and column, with no distance cap.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn msnip_aims_along_its_row_beyond_six_tiles() {
    let pack = support::pack();
    let hits = bolt_targets(pack, &[(9, 1)]);
    assert!(!hits.is_empty() && hits.iter().all(|&t| t == 0), "{hits:?}");
}

// At equal taunt the shot goes to the latest-deployed ally, not the nearest one: the later operator
// down the column is aimed at instead of the nearer one along the row.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn msnip_aims_at_the_latest_deployed_ally_on_its_cross() {
    let pack = support::pack();
    let hits = bolt_targets(pack, &[(9, 7), (12, 9)]);
    assert!(!hits.is_empty() && hits.iter().all(|&t| t == 1), "{hits:?}");
    // An ally off the row and the column is never aimed at.
    let hits = bolt_targets(pack, &[(10, 7)]);
    assert!(hits.is_empty(), "{hits:?}");
}

/// The first `per_cast` hits leave `gap` apart, the next cast's hits only after the skill cooldown.
fn assert_volley(hits: &[(f64, usize)], per_cast: usize, gap: f64) {
    assert!(hits.len() > per_cast, "{hits:?}");
    for pair in hits[..per_cast].windows(2) {
        assert!((pair[1].0 - pair[0].0 - gap).abs() < 0.04, "{hits:?}");
    }
    assert!(hits[per_cast].0 - hits[per_cast - 1].0 > 1., "{hits:?}");
}

// gunsho_2 targets like the msnip: one target on its whole row, with no six-tile cap. It fires three
// bolts 0.1 s apart.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gunsho_2_shoots_three_bolts_along_its_whole_row() {
    let pack = support::pack();
    let hits = shots(pack, GUNSHO, &[(9, 1)]);
    assert!(hits.iter().all(|&(_, t)| t == 0), "{hits:?}");
    assert_volley(&hits, 3, 0.1);
}

// The shot goes to the latest-deployed ally on the cross, not the nearest one; off the cross nobody is
// shot.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gunsho_2_aims_at_the_latest_deployed_ally_on_its_cross() {
    let pack = support::pack();
    let hits = shots(pack, GUNSHO, &[(9, 7), (12, 9)]);
    assert!(
        !hits.is_empty() && hits.iter().all(|&(_, t)| t == 1),
        "{hits:?}"
    );
    assert!(shots(pack, GUNSHO, &[(10, 7)]).is_empty());
}

// bdguad_2 targets the same way; its two shells leave 1.867 and 2.033 s into the clip, 1/6 s apart.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bdguad_2_throws_two_shells_along_its_whole_row() {
    let pack = support::pack();
    let hits = shots(pack, BDGUAD, &[(9, 1)]);
    assert!(hits.iter().all(|&(_, t)| t == 0), "{hits:?}");
    assert_volley(&hits, 2, 5. / 30.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bdguad_2_aims_at_the_latest_deployed_ally_on_its_cross() {
    let pack = support::pack();
    let hits = shots(pack, BDGUAD, &[(9, 7), (12, 9)]);
    assert!(
        !hits.is_empty() && hits.iter().all(|&(_, t)| t == 1),
        "{hits:?}"
    );
    assert!(shots(pack, BDGUAD, &[(10, 7)]).is_empty());
}

// These row shots can be used only while unblocked: a blocked shooter fights its blocker in melee and
// never shoots, not even at an ally further along its row.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blocked_attack_family_shooters_do_not_shoot() {
    let pack = support::pack();
    for key in [KEY, BDGUAD, GUNSHO] {
        let (hits, blocked) = run(pack, key, &[(9, 1), (9, 9)]);
        assert!(hits.is_empty(), "{key}: {hits:?}");
        assert!(blocked > 0.99, "{key} blocked only {blocked}");
    }
}

// An enemy skill's cooldown holds while it casts and restarts in full at the cast's end. The guard's
// 3.033333 s clip fits its 4 s attack interval and plays at full length, so the second volley comes
// 15 + 3.033333 s after the first, not 15 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bdguad_2_cross_bomb_cooldown_counts_from_its_cast_end() {
    let pack = support::pack();
    let hits = shots(pack, BDGUAD, &[(9, 1)]);
    assert!(hits.len() >= 3, "{hits:?}");
    let gap = hits[2].0 - hits[0].0;
    assert!((gap - (15. + 91. / 30.)).abs() < 0.04, "{gap} {hits:?}");
}
