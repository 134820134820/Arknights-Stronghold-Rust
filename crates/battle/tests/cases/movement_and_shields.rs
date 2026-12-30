//! Enemies on the move: shields, holding, waiting, shells and where the children of the dead appear.
use crate::attack_field::{board_spec, build_board, defender, scenario, step};
use serde_json::json;
use simcore_engine::engine::{DamagePath, AttackType, Battle, Buff, Flag, StatusEvent};
use simcore_model::combat::{DamageType, Status};

fn enemy(b: &Battle) -> usize {
    b.actors().iter().position(|a| a.is_enemy() && a.is_alive()).unwrap()
}

/// How many arts blows of `amount` the enemy takes before one costs it health.
fn blows_absorbed(b: &mut Battle, i: usize, amount: f64) -> usize {
    (0..9)
        .take_while(|_| {
            let hp = b.actors()[i].hp();
            b.deal_damage(i, crate::support::ordinary_damage(Some(0), DamageType::Arts, amount));
            b.actors()[i].hp() == hp
        })
        .count()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mudrock_and_the_mouse_king_carry_three_arts_shields() {
    for (key, last) in [("enemy_1511_mdrock", "ab:rockPower"), ("enemy_1509_mousek", "ab:sandDef")] {
        let mut b = scenario(vec![crate::attack_field::op("chess_char_1_05_a", 0, 4)], key, 7, 1);
        let i = enemy(&b);
        let layer = b.actors()[i].buffs().iter().find(|buff| buff.key == last).unwrap().absorption();
        assert!(layer > 1000., "{key}");
        let res = b.actors()[i].defenses().1;
        let raw = layer * 1.001 / (1. - res / 100.);
        // Each blow is a little more than one shield: two are gone after two, and the third takes the last.
        assert_eq!(blows_absorbed(&mut b, i, raw), 2, "{key}");
        assert!(!b.actors()[i].buffs().iter().any(|buff| buff.key == last), "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mudrock_cannot_be_stunned_while_it_renews_its_shield() {
    let mut b = scenario(vec![defender(6)], "enemy_1511_mdrock", 7, 1);
    let i = enemy(&b);
    let casting = |b: &Battle| b.actors()[i].buffs().iter().any(|buff| buff.key == "ab:rockSteady");
    let mut frames = 0;
    while !casting(&b) {
        step(&mut b, 1);
        frames += 1;
        assert!(frames < 30 * 30);
    }
    b.apply_status(Some(0), i, StatusEvent::new(Status::Stun, 0.5));
    assert!(!b.actors()[i].flag(Flag::Stun));
    let mut length = 0;
    while casting(&b) {
        step(&mut b, 1);
        length += 1;
    }
    assert!((39..=42).contains(&length), "{length}");
    b.apply_status(Some(0), i, StatusEvent::new(Status::Stun, 0.5));
    assert!(b.actors()[i].flag(Flag::Stun));
}

fn enemies(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&i| b.actors()[i].is_enemy()).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_that_grows_pushes_out_the_latest_held() {
    let mut b = scenario(vec![defender(4)], "enemy_1007_slime", 9, 3);
    let ids = enemies(&b);
    for &i in &ids {
        b.reposition_enemy(i, (4.4, 9.));
        step(&mut b, 3);
    }
    assert_eq!(b.actors()[0].blocked_enemies(), ids);
    b.set_enemy_block_weight(ids[0], 2.);
    assert_eq!(b.actors()[0].blocked_enemies(), &ids[..2]);
    assert_eq!(b.actors()[ids[2]].blocker(), None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shorter_reach_in_the_air_lets_the_far_drone_go() {
    let mut b = scenario(vec![defender(4)], "enemy_1005_yokai", 9, 2);
    let mut wings = Buff::new("test:wings", json!({"blockRadiusScale": 0.5}));
    wings.persist = true;
    wings.flags = json!({"liftoff": true, "blockFly": true});
    b.actor_mut(0).put(wings.clone());
    let ids = enemies(&b);
    b.reposition_enemy(ids[0], (4.5, 9.));
    b.reposition_enemy(ids[1], (5.2, 9.));
    step(&mut b, 3);
    assert_eq!(b.actors()[0].blocked_enemies(), ids);
    let mut short = Buff::new("test:wings", json!({}));
    short.persist = true;
    short.flags = wings.flags;
    b.actor_mut(0).put(short);
    step(&mut b, 1);
    assert_eq!(b.actors()[ids[1]].blocker(), None);
    step(&mut b, 3);
    assert_eq!(b.actors()[0].blocked_enemies(), &ids[..1]);
}

/// Whether the enemy has targets locked by an attack under way.
fn aiming(b: &Battle, i: usize) -> bool {
    !b.dump()["actors"][i]["swingTargets"].as_array().unwrap().is_empty()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_melee_under_way_is_not_cut_short_by_the_skill_of_a_freed_enemy() {
    let mut spec = board_spec(vec![defender(4)], "enemy_10001_trslim", 9, 1);
    spec["enemyOverrides"]["enemy_10001_trslim"]["stats"]["atk"] = json!(1);
    let mut b = build_board(spec);
    step(&mut b, 16);
    let i = enemy(&b);
    b.reposition_enemy(i, (4.5, 9.));
    step(&mut b, 3);
    for _ in 0..300 {
        if aiming(&b, i) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(aiming(&b, i));
    // Wounded below half, it could run on the very next frame.
    let half = b.actors()[i].max_hp() * 0.6;
    b.lose_hp(i, half, None, &[]);
    crate::attack_field::exit(&mut b, 0, false);
    let mut frames = 0;
    while !b.actors()[i].buffs().iter().any(|buff| buff.key == "ab:run") {
        step(&mut b, 1);
        frames += 1;
        assert!(frames < 200);
    }
    assert!((45..=50).contains(&frames), "{frames}");
}

/// One enemy that walks from column 9 to column 6, stands there for 3 s and goes on to its exit at column 2.
fn waiting(key: &str, units: Vec<serde_json::Value>) -> (Battle, usize) {
    let mut spec = board_spec(units, key, 9, 1);
    spec["routes"][0]["checkpoints"] = json!([{"type": "MOVE", "position": [9, 6]}, {"type": "WAIT_FOR_SECONDS", "time": 3}]);
    spec["enemyOverrides"][key]["stats"]["moveSpeed"] = json!(1);
    let mut b = build_board(spec);
    step(&mut b, 16);
    let i = enemy(&b);
    for _ in 0..600 {
        if b.actors()[i].route_wait_remaining().is_some() {
            return (b, i);
        }
        step(&mut b, 1);
    }
    panic!("{key} never waited");
}

fn frames_until(b: &mut Battle, mut done: impl FnMut(&Battle) -> bool) -> usize {
    for n in 0..900 {
        if done(b) {
            return n;
        }
        step(b, 1);
    }
    panic!("it never happened");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_wait_on_the_route_runs_on_under_control() {
    let slime = "enemy_1007_slime";
    let leaves = |b: &mut Battle, i: usize| {
        let (x, _) = b.actors()[i].position();
        frames_until(b, |b| b.actors()[i].position().0 < x - 0.01)
    };
    let (mut b, i) = waiting(slime, vec![]);
    let free = leaves(&mut b, i);
    let (mut b, i) = waiting(slime, vec![]);
    assert!(b.apply_status(None, i, StatusEvent::new(Status::Stun, 2.)));
    assert!(leaves(&mut b, i).abs_diff(free) <= 1);
    let (mut b, i) = waiting(slime, vec![]);
    assert!(b.apply_status(None, i, StatusEvent::new(Status::Stun, 4.)));
    let stunned = leaves(&mut b, i);
    assert!((120..=125).contains(&stunned), "{stunned}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_moved_onto_its_exit_leaves_while_stunned() {
    let mut b = scenario(vec![], "enemy_1007_slime", 9, 1);
    let i = enemy(&b);
    assert!(b.apply_status(None, i, StatusEvent::new(Status::Stun, 5.)));
    b.reposition_enemy(i, (2., 9.));
    step(&mut b, 1);
    assert!(!b.actors()[i].is_alive());
}

fn child(b: &Battle, parent: usize) -> Option<usize> {
    (0..b.actors().len()).find(|&i| i != parent && b.actors()[i].is_enemy() && b.actors()[i].is_alive())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_reborn_come_out_at_the_centre_of_the_tile() {
    for key in ["enemy_1361_dthrow", "enemy_1362_dfat"] {
        for (x, tile) in [(6.3, 6.), (6.7, 7.), (6.5, 6.)] {
            let mut b = scenario(vec![], key, 9, 1);
            let parent = enemy(&b);
            b.reposition_enemy(parent, (x, 9.2));
            b.lose_hp(parent, 1e9, None, &[]);
            frames_until(&mut b, |b| child(b, parent).is_some());
            let (cx, cy) = b.actors()[child(&b, parent).unwrap()].position();
            assert!((cx - tile).abs() < 0.15 && (cy - 9.).abs() < 0.15, "{key} {x}: {cx} {cy}");
        }
    }
}

fn living(b: &Battle, key: &str) -> Vec<usize> {
    (0..b.actors().len()).filter(|&i| b.actors()[i].key() == key && b.actors()[i].is_alive()).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blood_amber_comes_out_at_the_centre_of_the_tile() {
    for (key, count) in [("enemy_1360_dfello", 1), ("enemy_1363_spnshd_2", 2)] {
        let mut b = scenario(vec![], key, 9, 1);
        let parent = enemy(&b);
        b.reposition_enemy(parent, (6.4, 9.3));
        b.lose_hp(parent, 1e9, None, &[]);
        step(&mut b, 2);
        let ambers = living(&b, "enemy_1367_dseed");
        assert_eq!(ambers.len(), count, "{key}");
        for i in ambers {
            let (x, y) = b.actors()[i].position();
            assert!((x - 6.).abs() < 0.15 && (y - 9.).abs() < 0.15, "{key}: {x} {y}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn what_a_parasite_makes_of_blood_amber_walks_to_the_exit() {
    let (host, parasite) = ("enemy_1360_dfello", "enemy_9030_acpara");
    let mut spec = board_spec(vec![], host, 9, 1);
    spec["spawns"].as_array_mut().unwrap().push(json!({"time": 0.1, "enemyKey": parasite, "routeIndex": 0}));
    spec["enemyOverrides"][parasite]["stats"] = json!({"atk": 0, "maxHp": 100000, "moveSpeed": 0.001});
    let mut b = build_board(spec);
    step(&mut b, 16);
    let parent = living(&b, host)[0];
    // out of the parasite's reach as it falls, so that only the amber turns
    let near = living(&b, parasite)[0];
    b.reposition_enemy(near, (3., 9.));
    step(&mut b, 2);
    b.lose_hp(parent, 1e9, None, &[]);
    step(&mut b, 2);
    b.reposition_enemy(near, (9., 9.));
    frames_until(&mut b, |b| living(b, "enemy_1367_dseed").is_empty());
    let tumour = living(&b, "enemy_1221_dzomg");
    assert_eq!(tumour.len(), 1);
    let (from, _) = b.actors()[tumour[0]].position();
    assert!((from - 9.).abs() < 0.2, "{from}");
    let mut last = from;
    for _ in 0..3600 {
        if !b.actors()[tumour[0]].is_alive() {
            break;
        }
        last = b.actors()[tumour[0]].position().0;
        step(&mut b, 1);
    }
    assert!(!b.actors()[tumour[0]].is_alive() && last < 2.6, "it left at {last}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_reborn_do_not_stand_out_the_rest_of_the_wait() {
    let (mut b, parent) = waiting("enemy_1362_dfat", vec![]);
    b.lose_hp(parent, 1e9, None, &[]);
    frames_until(&mut b, |b| child(b, parent).is_some());
    let i = child(&b, parent).unwrap();
    let (x, _) = b.actors()[i].position();
    let frames = frames_until(&mut b, |b| b.actors()[i].position().0 < x - 0.01);
    assert!(frames < 45, "{frames}");
}

/// When the first shell of a bombardier with 3000 attack goes off on an operator, and for how much, its attack halved
/// from `cut` seconds on.
fn first_shell(cut: f64) -> (f64, f64) {
    let key = "enemy_1361_dthrow";
    let mut spec = board_spec(vec![defender(6)], key, 9, 1);
    spec["enemyOverrides"][key]["stats"]["atk"] = json!(3000);
    spec["enemyOverrides"][key]["stats"]["maxHp"] = json!(1e7);
    let mut b = build_board(spec);
    step(&mut b, 16);
    let i = enemy(&b);
    let hp = b.actors()[0].hp();
    let mut whole = true;
    frames_until(&mut b, |b| b.actors()[0].hp() < hp || b.time() >= cut);
    if b.actors()[0].hp() == hp {
        let mut half = Buff::new("test:half", json!({"atkMul": 0.5}));
        half.persist = true;
        b.actor_mut(i).put(half);
        whole = false;
        frames_until(&mut b, |b| b.actors()[0].hp() < hp);
    }
    assert_eq!(whole, cut.is_infinite());
    (b.time(), hp - b.actors()[0].hp())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shell_strikes_with_the_attack_of_the_moment_it_lands() {
    let (at, whole) = first_shell(f64::INFINITY);
    // it lies 4 s on its fuse
    let (_, half) = first_shell(at - 2.);
    assert!((whole - half - 1500.).abs() < 1., "{half} of {whole}");
}

#[derive(Debug, Default)]
struct Hits(Vec<(DamagePath, AttackType, Vec<&'static str>)>);

/// The distinct kinds of skill damage dealt in `seconds`.
fn skill_hits(b: &mut Battle, seconds: usize) -> Vec<(DamagePath, AttackType, Vec<&'static str>)> {
    b.hooks_mut().on_damage_taken.on(0, false, |b: &mut Battle, _, d, _| {
        let hit = (d.path, d.attack_type, d.tags.to_vec());
        let seen = &mut b.content_mut().get_or_default::<Hits>().0;
        if d.is_skill && !seen.contains(&hit) {
            seen.push(hit);
        }
    });
    step(b, seconds * 30);
    std::mem::take(&mut b.content_mut().get_or_default::<Hits>().0)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skill_damage_carries_its_way_and_type() {
    for key in ["enemy_10027_vtsk", "enemy_1225_dkmage", "enemy_1275_dwlock_2", "enemy_2050_smsha"] {
        let mut spec = board_spec([6, 5, 4].map(defender).to_vec(), key, 9, 1);
        spec["enemyOverrides"][key]["stats"]["atk"] = json!(1);
        let mut b = build_board(spec);
        let hits = skill_hits(&mut b, 60);
        assert!(!hits.is_empty() && hits.iter().all(|h| h.0 == DamagePath::Ranged), "{key} {hits:?}");
    }
    let gun = "enemy_10122_uacann_2";
    let mut spec = board_spec([6, 5, 4].map(defender).to_vec(), gun, 9, 1);
    spec["enemyOverrides"][gun]["stats"]["atk"] = json!(1);
    let hits = skill_hits(&mut build_board(spec), 60);
    let of = |tag: &str| hits.iter().find(|h| h.2.contains(&tag)).map(|h| (h.0, h.1));
    assert_eq!(of("splash"), Some((DamagePath::Ranged, AttackType::Normal)), "{hits:?}");
    assert_eq!(of("burning"), Some((DamagePath::NotApplicable, AttackType::Buff)), "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_embers_of_reed_burn_as_a_buff() {
    let mut b = crate::operator_field::scenario("char_1020_reed2", 2, 2, None, 20, |_| {});
    crate::operator_field::cast(&mut b);
    let hits = skill_hits(&mut b, 12);
    let ember = hits.iter().find(|h| h.2.contains(&"scorch"));
    assert_eq!(ember.map(|h| h.1), Some(AttackType::Buff), "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_flower_bites_the_most_hated_in_reach() {
    let mut other = defender(7);
    other["row"] = json!(10);
    let mut b = scenario(vec![defender(6), other], "enemy_10003_trwlpl_2", 9, 1);
    let i = enemy(&b);
    assert!(b.apply_status(None, i, StatusEvent::new(Status::Stun, 1.)));
    b.reposition_enemy(i, (6.5, 9.3));
    frames_until(&mut b, |b| b.actors()[i].blocker().is_some());
    assert_eq!(b.actors()[i].blocker(), Some(0));
    assert_eq!(b.enemy_skill_targets(i, 1.), [0, 1]);
    frames_until(&mut b, |b| b.actors()[..2].iter().any(|a| !a.is_alive()));
    assert!(b.actors()[0].is_alive() && !b.actors()[1].is_alive());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_flyer_has_inertia() {
    let key = "enemy_1005_yokai";
    let mut spec = board_spec(vec![], key, 9, 1);
    spec["routes"][0]["checkpoints"] = json!([{"type": "MOVE", "position": [9, 6]}, {"type": "MOVE", "position": [6, 6]}]);
    spec["enemyOverrides"][key]["stats"]["moveSpeed"] = json!(2);
    let mut b = build_board(spec);
    frames_until(&mut b, |b| b.actors().iter().any(|a| a.is_enemy()));
    let i = enemy(&b);
    let start = b.actors()[i].position();
    step(&mut b, 1);
    let second = start.0 - b.actors()[i].position().0;
    // 2/3 of its speed after the frame it came in, and 2/3 of what is missing on the next
    assert!((second - 8. / 9. / 30.).abs() < 1e-6, "{second}");
    let mut turn = 0;
    let mut last = b.actors()[i].position();
    frames_until(&mut b, |b| {
        let now = b.actors()[i].position();
        turn += usize::from((now.0 - last.0).abs() > 1e-4 && (now.1 - last.1).abs() > 1e-4);
        last = now;
        now.1 < 7.
    });
    assert!(turn > 3, "{turn}");
}
