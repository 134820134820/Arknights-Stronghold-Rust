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
        .min_by_key(|&(r, c)| (r - row).abs() + (c - col).abs())
}

/// Nearest by squared distance, lowest row then column on a tie: a diagonal tile ranks ahead of one two
/// straight steps away, and the range's order does not matter.
fn euclid_pick(b: &Battle, i: usize) -> Option<Tile> {
    let (row, col) = b.actors()[i].tile();
    b.range_tiles_of(i)
        .filter(|&p| b.battlefield().walkable(p))
        .min_by_key(|&(r, c)| ((r - row).pow(2) + (c - col).pow(2), r, c))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sargon_quicksand_takes_the_first_listed_tile_at_the_least_manhattan_distance() {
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
        .find(|&&i| nearest_pick(&b, i).is_some() && nearest_pick(&b, i) != euclid_pick(&b, i))
        .expect("a caster whose range ranks a diagonal tile and a straight one differently");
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
