//! 萨尔贡 power tier: a skill start lays quicksand on the nearest walkable tile of the caster's range.
use crate::support;

use serde_json::json;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::Status;

type Tile = (i32, i32);

// On act3autochess_m03 the crates beside the lanes can be stood on but not walked, so a caster there gets
// no sand under its own feet and the sand goes to a lane tile of its range.
const MEMBERS: [(&str, i64, i64, &str); 6] = [
    ("chess_char_2_03_b", 9, 5, "RIGHT"),
    ("chess_char_5_23_a", 11, 8, "RIGHT"),
    ("chess_char_5_18_a", 11, 7, "LEFT"),
    ("chess_char_4_24_b", 10, 7, "RIGHT"),
    ("chess_char_3_02_b", 10, 8, "LEFT"),
    ("chess_char_2_04_b", 11, 5, "RIGHT"),
];

fn field(pack: &simcore::pack::Pack) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = MEMBERS
        .iter()
        .enumerate()
        .map(|(i, (id, row, col, dir))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": id, "row": row, "col": col, "dir": dir,
                   "items": [], "skillIndex": 0, "potential": 1})
        })
        .collect();
    spec["players"][0]["bonds"] =
        json!({"sargonShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    spec["spawns"] = json!([{"time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data).unwrap()
}

/// The expected pick: the first walkable tile of the attack range, in its listed order, at the least
/// Manhattan distance from the caster's tile.
fn nearest_pick(b: &Battle, i: usize) -> Option<Tile> {
    let (row, col) = b.actors()[i].tile();
    b.range_tiles_of(i)
        .filter(|&p| b.battlefield().walkable(p))
        .min_by_key(|&(r, c)| ((r - row).abs() + (c - col).abs(), r, c))
}

/// The first of the nearest tiles in the order the range lists them, which turns with the caster.
fn listed_pick(b: &Battle, i: usize) -> Option<Tile> {
    let (row, col) = b.actors()[i].tile();
    b.range_tiles_of(i)
        .filter(|&p| b.battlefield().walkable(p))
        .min_by_key(|&(r, c)| (r - row).abs() + (c - col).abs())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sargon_quicksand_takes_the_first_tile_at_the_least_manhattan_distance() {
    let pack = support::pack();
    let mut b = field(pack);
    let slime = loop {
        support::step(&mut b).unwrap();
        if let Some(e) =
            (0..b.actors().len()).find(|&i| b.actors()[i].is_enemy() && b.actors()[i].alive)
        {
            break e;
        }
        assert!(b.time() < 5., "the slime never came");
    };
    assert!(b.apply_status(None, slime, StatusEvent::new(Status::Stun, 60.)));
    let casters: Vec<usize> = (0..b.actors().len())
        .filter(|&i| b.actors()[i].key().starts_with("chess_"))
        .collect();
    let caster = *casters
        .iter()
        .find(|&&i| nearest_pick(&b, i).is_some() && nearest_pick(&b, i) != listed_pick(&b, i))
        .expect("a caster whose range lists another of the nearest tiles first");
    let tile = nearest_pick(&b, caster).unwrap();
    let cost = b.actors()[caster].skill_definition().unwrap().cost;
    b.gain_skill_points(caster, cost, SpSource::Talent, SpGainOptions::default());
    assert!(b.activate_ready_skill(caster, SkillActivation::StoredCharge));
    // the sand slows whatever stands on it: move the stunned slime there and wait a checker tick
    b.actor_mut(slime)
        .set_position((f64::from(tile.1), f64::from(tile.0)));
    let mut slowed = false;
    for _ in 0..30 * 2 {
        support::step(&mut b).unwrap();
        if b.actors()[slime]
            .buffs()
            .iter()
            .any(|x| x.key == "slowdown")
        {
            slowed = true;
            break;
        }
    }
    assert!(
        slowed,
        "no quicksand on {tile:?} (caster {})",
        b.actors()[caster].key()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_sand_of_two_seats_shares_one_checker() {
    #[derive(Debug, Default)]
    struct Burns(Vec<f64>);
    let mut spec = crate::base_spec();
    let bonds = json!({"sargonShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    let units = |col: i64| {
        let mut units: Vec<_> = MEMBERS.iter().enumerate().map(|(i, (id, row, _, _))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": id, "row": row, "col": col, "dir": "RIGHT",
                   "items": [], "skillIndex": 0, "potential": 1})
        }).collect();
        units.truncate(1);
        json!(units)
    };
    spec["kind"] = json!("unite");
    spec["rect"]["c1"] = json!(18);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    spec["players"][0]["units"] = units(5);
    spec["players"][0]["bonds"] = bonds;
    let mut other = spec["players"][0].clone();
    other["playerId"] = json!("ai_1");
    other["seat"] = json!(1);
    other["colOffset"] = json!(8);
    other["units"] = units(8);
    spec["players"].as_array_mut().unwrap().push(other);
    spec["spawns"] = json!([{"time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1e9, "moveSpeed": 0}}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    for _ in 0..20 {
        support::step(&mut b).unwrap();
    }
    let slime = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    let tiles = [0, 1].map(|i| {
        let tile = nearest_pick(&b, i).unwrap();
        if !b.actors()[i].active {
            b.gain_skill_points(i, 200., SpSource::Talent, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        tile
    });
    assert_ne!(tiles[0], tiles[1]);
    b.hooks_mut().on_damage_hit.on(1000, false, |b, _, hit| {
        if hit.tags.contains(&"bond:sargon") {
            let now = b.time();
            b.content_mut().get_or_default::<Burns>().0.push(now);
        }
    });
    let start = b.time();
    for frame in 0..30 * 6 {
        for i in [0, 1] {
            b.stop_skill(i);
        }
        let (row, col) = tiles[usize::from(frame % 9 > 4)];
        b.actor_mut(slime).set_position((f64::from(col), f64::from(row)));
        support::step(&mut b).unwrap();
    }
    let burns = &b.content().get::<Burns>().unwrap().0;
    assert_eq!(burns.len(), 1, "{burns:?}");
    assert!((burns[0] - start - 5.).abs() < 0.1, "{burns:?} from {start}");
}
