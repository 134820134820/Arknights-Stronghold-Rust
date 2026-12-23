// 克莱门莎 S2 放逐舱: which enemies board the cabin and how it carries them.
use crate::support;

use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, Flag, SkillActivation, SpGainOptions, SpSource,
};
use simcore_model::combat::DamageType;

const CLEMNT: &str = "chess_char_6_04_a";

/// Clemence on (9,3) facing right with S2 (row 9 is open ground to col 10); `enemies` spawn at 0.1 s on row 9 and barely move.
fn field(pack: &simcore::pack::Pack, enemies: &[&str]) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": CLEMNT, "row": 9, "col": 3, "dir": "RIGHT",
        "items": [], "skillIndex": 1, "potential": 6
    }]);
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
    support::build(&spec, &data).unwrap()
}

fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

fn enemies(b: &Battle) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
        .collect()
}

fn spawned(b: &mut Battle, n: usize) -> Vec<usize> {
    for _ in 0..90 {
        let list = enemies(b);
        if list.len() >= n {
            return list;
        }
        step(b, 1);
    }
    panic!("enemies did not spawn");
}

/// Give the enemy exactly `mass` 重量 (MASS_LEVEL) and put it at (x, row 9).
fn place(b: &mut Battle, j: usize, x: f64, mass: f64) {
    let base = b.actors()[j].mass();
    let mut buff = Buff::new("test:mass", json!({"massFlat": mass - base}));
    buff.persist = true;
    b.actor_mut(j).put(buff);
    b.actor_mut(j).set_position((x, 9.));
    assert!((b.actors()[j].mass() - mass).abs() < 1e-9);
}

fn carried(b: &Battle, j: usize) -> bool {
    b.actors()[j]
        .buffs()
        .iter()
        .any(|buff| buff.key.starts_with("clemnt:carry:"))
}

fn cast(b: &mut Battle) {
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..30 {
        if b.actors()[0].active {
            return;
        }
        step(b, 1);
    }
    panic!("S2 did not start");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_keeps_the_mass_of_a_passenger_that_left() {
    // Boarding adds the passenger's mass to the cabin, which takes one only while
    // the total stays within 8. A passenger leaving gives nothing back.
    let pack = support::pack();
    let mut b = field(pack, &["enemy_1007_slime", "enemy_1007_slime"]);
    let list = spawned(&mut b, 2);
    let (first, second) = (list[0], list[1]);
    place(&mut b, first, 3.6, 5.);
    place(&mut b, second, 5.4, 4.);
    cast(&mut b);
    step(&mut b, 6);
    assert!(carried(&b, first));
    b.kill_wave_actor(first, None);
    step(&mut b, 30);
    assert!(
        !carried(&b, second),
        "5 of 8 stays spent after the first passenger left"
    );
}
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_skips_giant_units() {
    // The cabin never takes giant bosses. This one's weight of 1 would otherwise fit.
    let pack = support::pack();
    let mut b = field(pack, &["enemy_1521_dslily", "enemy_1007_slime"]);
    let list = spawned(&mut b, 2);
    let (giant, small) = (
        *list
            .iter()
            .find(|&&j| b.actors()[j].enemy_shape().is_some())
            .unwrap(),
        *list
            .iter()
            .find(|&&j| b.actors()[j].enemy_shape().is_none())
            .unwrap(),
    );
    // Its own 自缚 would also keep it off; take that away so only the giant rule is left.
    b.actor_mut(giant).remove("boss:selfBound");
    place(&mut b, giant, 4.5, 1.);
    place(&mut b, small, 4.5, 1.);
    cast(&mut b);
    step(&mut b, 20);
    assert!(carried(&b, small));
    assert!(!carried(&b, giant));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_pulls_a_passenger_only_once_it_falls_behind() {
    // A passenger is set to the cabin's position only when it is behind the cabin along its direction.
    let pack = support::pack();
    let mut b = field(pack, &["enemy_1007_slime"]);
    let j = spawned(&mut b, 1)[0];
    place(&mut b, j, 4.5, 1.);
    cast(&mut b);
    for _ in 0..30 {
        if carried(&b, j) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(carried(&b, j));
    // Boarded while the cabin's centre is still short of it: it waits where it stood.
    let boarded = b.actors()[j].position();
    step(&mut b, 3);
    assert_eq!(b.actors()[j].position(), boarded);
    step(&mut b, 12);
    let (x, y) = b.actors()[j].position();
    assert!(
        x > boarded.0 + 0.3 && y == 9.,
        "it rides once the cabin has passed: {x}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_passengers_cannot_act_or_be_hurt_or_selected() {
    // The cabin's hit isolates each passenger: 无法行动 + 不可阻挡 + 无敌, the same effects as sleep.
    // A passenger is not asleep, though: attacks that can reach sleeping enemies cannot select it.
    let pack = support::pack();
    let mut b = field(pack, &["enemy_1007_slime"]);
    let j = spawned(&mut b, 1)[0];
    place(&mut b, j, 3.6, 1.);
    cast(&mut b);
    step(&mut b, 3);
    assert!(carried(&b, j));
    let a = &b.actors()[j];
    assert!(a.flag(Flag::Stun) && a.flag(Flag::Invulnerable) && a.flag(Flag::Unblockable));
    assert!(!a.flag(Flag::Sleep));
    assert!(a.flag(Flag::Untargetable));
    assert!(!a.is_selectable_foe() && !a.is_area_target());
    assert!(!b.can_target_with_profile(0, j));
    let hp = b.actors()[j].current_hp();
    let mut hit = DamageEvent::new(Some(0), DamageType::True, 1000.);
    hit.ignore_sleep = true;
    b.deal_damage(j, hit);
    assert_eq!(b.actors()[j].current_hp(), hp);
}

// The cabin never hits an untargetable enemy, so a sleeping one does not board.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_passes_over_a_sleeping_enemy() {
    let pack = support::pack();
    let mut b = field(pack, &["enemy_1007_slime"]);
    let e = spawned(&mut b, 1)[0];
    place(&mut b, e, 4.5, 1.);
    b.apply_status(
        Some(0),
        e,
        simcore_engine::engine::StatusEvent::new(simcore_model::combat::Status::Sleep, 30.),
    );
    cast(&mut b);
    step(&mut b, 30);
    assert!(!carried(&b, e), "a sleeping enemy boarded");
}

// The cabin hits an enemy once. One too heavy at that hit (a 5 already aboard, 4 more would pass the 8)
// stays behind even when it turns lighter while the cabin still touches it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_does_not_retry_an_enemy_it_already_hit() {
    let pack = support::pack();
    // `heavy_until`: frames after the cast during which the second enemy weighs 4, then 3.
    let run = |heavy_until: Option<usize>| -> Option<usize> {
        let mut b = field(pack, &["enemy_1007_slime", "enemy_1007_slime"]);
        let list = spawned(&mut b, 2);
        let (first, second) = (list[0], list[1]);
        place(&mut b, first, 4., 5.);
        place(
            &mut b,
            second,
            5.,
            if heavy_until.is_some() { 4. } else { 3. },
        );
        cast(&mut b);
        for frame in 0..60 {
            if heavy_until == Some(frame) {
                let x = b.actors()[second].position().0;
                b.actor_mut(second).remove("test:mass");
                place(&mut b, second, x, 3.);
            }
            step(&mut b, 1);
            if carried(&b, second) {
                return Some(frame);
            }
        }
        None
    };
    let boards = run(None).expect("a light enough enemy in the cabin's way boards");
    assert_eq!(
        run(Some(boards + 3)),
        None,
        "boarded on a second hit after turning lighter"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_cabin_catches_a_trigger_touching_its_side() {
    for (gap, expected) in [(0.45, true), (0.7, false), (0.6, true)] {
        let mut b = field(support::pack(), &["enemy_1007_slime"]);
        let j = spawned(&mut b, 1)[0];
        place(&mut b, j, 5.1, 1.);
        b.actor_mut(j).set_position((5.1, 9. + gap));
        assert!(
            b.battlefield()
                .ground_reachable(b.actors()[j].tile(), (9, 5))
        );
        let (x, y) = b.actors()[j].position();
        assert!(b.actors()[j].overlaps_box(x + 0.61, y + 0.61, 0.55, 0.55));
        assert!(!b.actors()[j].overlaps_box(x + 0.63, y + 0.63, 0.55, 0.55));
        cast(&mut b);
        let mut caught = false;
        for _ in 0..60 {
            // Hold the trial position fixed despite pathing and the cabin's pull.
            b.actor_mut(j).set_position((x, y));
            step(&mut b, 1);
            if carried(&b, j) {
                caught = true;
                break;
            }
        }
        assert_eq!(caught, expected, "{gap}");
    }
}
