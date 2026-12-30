use crate::attack_field::{board_spec, build_board, defender, scenario, step};
use serde_json::json;
use simcore_engine::engine::{DamagePath, AttackType, Battle, StatusEvent};
use simcore_model::combat::Status;

fn enemy(b: &Battle) -> usize {
    b.actors()
        .iter()
        .position(|a| a.is_enemy() && a.is_alive())
        .unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ranged_bombs_distinguish_the_main_hit_from_splash() {
    #[derive(Default, Debug)]
    struct Hits(Vec<AttackType>);
    for key in ["enemy_1040_bombd", "enemy_10147_nsbomb"] {
        let mut spec = board_spec(vec![defender(5), defender(6)], key, 6, 1);
        spec["enemyOverrides"][key]["stats"]["atk"] = json!(1000);
        let mut b = build_board(spec);
        b.hooks_mut().on_damage_taken.on(0, false, |b, _, d, _| {
            if d.tags.contains(&"enemyAbility") {
                assert_eq!(d.path, DamagePath::Ranged);
                b.content_mut()
                    .get_or_default::<Hits>()
                    .0
                    .push(d.attack_type);
            }
        });
        step(&mut b, 130);
        let hits = &b.content_mut().get_or_default::<Hits>().0;
        let main = if key == "enemy_1040_bombd" {
            AttackType::Normal
        } else {
            AttackType::Splash
        };
        assert_eq!(hits.as_slice(), [main, AttackType::Splash], "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn death_eye_line_has_a_fixed_buff_type_and_a_ranged_path() {
    #[derive(Default, Debug)]
    struct Pulses(usize);
    let key = "enemy_1275_dwlock_2";
    let mut spec = board_spec([6, 5, 4].map(defender).to_vec(), key, 9, 1);
    spec["enemyOverrides"][key]["stats"]["atk"] = json!(1);
    let mut b = build_board(spec);
    b.hooks_mut().on_damage_taken.on(0, false, |b, _, d, _| {
        if d.is_skill && d.tags.contains(&"enemyAbility") {
            assert_eq!(d.path, DamagePath::Ranged);
            assert_eq!(d.attack_type, AttackType::Buff);
            b.content_mut().get_or_default::<Pulses>().0 += 1;
        }
    });
    step(&mut b, 60 * 30);
    assert!(b.content_mut().get_or_default::<Pulses>().0 > 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stopped_enemy_starts_the_wait_after_reaching_the_checkpoint() {
    for state in ["stun", "freeze", "cast", "block"] {
        let units = if state == "block" {
            vec![defender(6)]
        } else {
            vec![]
        };
        let mut spec = board_spec(units, "enemy_1007_slime", 9, 1);
        spec["routes"][0]["checkpoints"] = json!([
            {"type": "MOVE", "position": [9, 6]}, {"type": "WAIT_FOR_SECONDS", "time": 3}
        ]);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let i = enemy(&b);
        match state {
            "cast" => b.actor_mut(i).hold_turns(90),
            "block" => {
                b.reposition_enemy(i, (6.5, 9.));
                step(&mut b, 12);
                assert_eq!(b.actors()[i].blocker(), Some(0));
            }
            _ => {
                let status = if state == "stun" {
                    Status::Stun
                } else {
                    Status::Freeze
                };
                assert!(b.apply_status(None, i, StatusEvent::new(status, 3.)));
            }
        }
        b.reposition_enemy(i, (6., 9.));
        step(&mut b, 7);
        let left = b.actors()[i].route_wait_remaining().unwrap();
        assert!((left - (3. - 6. * b.dt())).abs() < 1e-8, "{state}: {left}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dsfull_can_spawn_on_a_fence() {
    let mut b = scenario(vec![], "enemy_1437_dsfull", 9, 1);
    let i = enemy(&b);
    assert!(!b.battlefield().passable((10, 7)));
    b.reposition_enemy(i, (7.1, 10.));
    b.kill_wave_actor(i, None);
    assert_eq!(b.actors()[enemy(&b)].position(), (7., 10.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_flyer_disappears_on_arrival_and_reappears_when_the_wait_ends() {
    let key = "enemy_1005_yokai";
    let mut spec = board_spec(vec![], key, 9, 1);
    spec["routes"][0]["motion"] = json!("FLY");
    spec["routes"][0]["checkpoints"] = json!([
        {"type":"MOVE","position":[9,7]}, {"type":"DISAPPEAR"},
        {"type":"WAIT_FOR_SECONDS","time":3}, {"type":"APPEAR_AT_POS","position":[12,6]}
    ]);
    spec["enemyOverrides"][key]["stats"]["moveSpeed"] = json!(1.);
    let mut b = build_board(spec);
    step(&mut b, 16);
    let i = enemy(&b);
    for _ in 0..150 {
        if b.actors()[i].position().0 <= 7.05 {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[i].is_hidden());
    step(&mut b, 90);
    assert!(b.actors()[i].is_hidden());
    step(&mut b, 1);
    assert!(!b.actors()[i].is_hidden());
    assert_eq!(b.actors()[i].position(), (6., 12.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flight_turns_using_previous_velocity_and_turn_rate() {
    for (key, factor) in [("enemy_1005_yokai", 20.), ("enemy_1355_mrfly", 8.)] {
        let mut spec = board_spec(vec![], key, 9, 1);
        spec["routes"][0]["motion"] = json!("FLY");
        spec["routes"][0]["checkpoints"] = json!([
            {"type": "MOVE", "position": [9, 7]}, {"type": "MOVE", "position": [12, 7]}
        ]);
        spec["enemyOverrides"][key]["stats"]["moveSpeed"] = json!(1.);
        let mut b = build_board(spec);
        let dt = b.dt();
        let (mut x, mut y) = (9_f64, 9_f64);
        let (mut vx, mut vy) = (0., 0.);
        let mut turned = false;
        for _ in 0..180 {
            step(&mut b, 1);
            if !b.actors().iter().any(|a| a.is_enemy()) {
                continue;
            }
            turned |= x - 7. <= 0.05;
            let (dx, dy) = (7. - x, if turned { 12. } else { 9. } - y);
            let scale = 0.5 / dx.hypot(dy);
            vx += (dx * scale - vx) * factor * dt;
            vy += (dy * scale - vy) * factor * dt;
            x += vx * dt;
            y += vy * dt;
            let (px, py) = b.actors()[enemy(&b)].position();
            assert!(
                (px - x).hypot(py - y) < 1e-6,
                "{key}: ({px}, {py}) vs ({x}, {y})"
            );
        }
        assert!(turned && y > 9.5);
    }
}
