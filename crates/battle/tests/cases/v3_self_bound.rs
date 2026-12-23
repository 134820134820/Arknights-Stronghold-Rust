// 规程 leaders' self-applied flags and the moves that respect them (余 S2, 克莱门莎 S2).
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Flag, SkillActivation, SpGainOptions, SpSource};

/// `unit` on (9,3) facing right; `enemies` spawn at 0.1 s on row 9 and barely move.
fn field(
    pack: &simcore::pack::Pack,
    unit: Option<(&str, usize)>,
    enemies: &[&str],
    edit: impl FnOnce(&mut Value),
) -> Battle {
    let mut spec = crate::base_spec();
    if let Some((chess, skill)) = unit {
        spec["players"][0]["units"] = json!([{
            "uid": 1, "kind": "chess", "chessId": chess, "row": 9, "col": 3, "dir": "RIGHT",
            "items": [], "skillIndex": skill, "potential": 6
        }]);
    }
    spec["routes"][0]["start"] = json!([9, 9]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!(
        enemies
            .iter()
            .map(|key| json!({"time": 0.1, "enemyKey": key, "count": 1, "interval": 0.1, "routeIndex": 0}))
            .collect::<Vec<_>>()
    );
    let mut overrides = json!({});
    for key in enemies {
        overrides[*key] = json!({"stats": {"maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001}});
    }
    spec["enemyOverrides"] = overrides;
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    edit(&mut data);
    support::build(&spec, &data).unwrap()
}

fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

fn spawned(b: &mut Battle, n: usize) -> Vec<usize> {
    for _ in 0..90 {
        let list: Vec<_> = (0..b.actors().len())
            .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
            .collect();
        if list.len() >= n {
            return list;
        }
        step(b, 1);
    }
    panic!("enemies did not spawn");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_mech_and_cocoon_hold_their_abnormal_flags() {
    // Both are 自缚 (cannot be moved), cannot be blocked and are immune to unbalance.
    let pack = support::pack();
    for key in [
        "enemy_9029_acfnc",
        "enemy_9029_acfnc_2",
        "enemy_9035_acspider",
        "enemy_9035_acspider_2",
    ] {
        let mut b = field(pack, None, &[key], |_| {});
        let j = spawned(&mut b, 1)
            .into_iter()
            .find(|&j| b.actors()[j].key() == key)
            .unwrap();
        let a = &b.actors()[j];
        assert!(a.flag(Flag::SelfBound), "{key}");
        assert!(a.flag(Flag::Unblockable), "{key}");
        assert!(a.flag(Flag::NoDisplace), "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_s2_leaves_teleport_immune_enemies_where_they_stand() {
    // 余 S2's teleport skips enemies immune to teleport.
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_4_07_a", 1)),
        &["enemy_1007_slime", "enemy_1001_bigbo"],
        |data| data["wave"]["enemy_1007_slime"]["immune"] = json!(["teleport"]),
    );
    let list = spawned(&mut b, 2);
    let immune = *list
        .iter()
        .find(|&&j| b.actors()[j].key() == "enemy_1007_slime")
        .unwrap();
    let other = *list.iter().find(|&&j| j != immune).unwrap();
    b.actor_mut(immune).set_position((5., 9.));
    b.actor_mut(other).set_position((4., 9.));
    step(&mut b, 30);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    step(&mut b, 30);
    assert_eq!(b.actors()[0].skill_casts(), 1);
    assert_eq!(b.actors()[immune].tile(), (9, 5));
    assert_eq!(b.actors()[other].tile(), (9, 3));
}
