use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Frame};

const DT: f64 = Frame::FIELD.seconds;

fn fixture(kind: &str, egir: bool, start_dead: bool, lead_in: bool) -> Value {
    let mut spec = crate::base_spec();
    spec["kind"] = json!(kind);
    spec["spawns"] = json!([]);
    spec["routes"] = json!([]);
    spec["waveId"] = Value::Null;
    spec["flags"]["layerGainsEnabled"] = json!(kind == "normal");
    if lead_in {
        spec["flags"]["leadIn"] = json!(3.9);
        spec["flags"]["startOpCooldown"] = json!(4.1);
    }
    let mut second = spec["players"][0]["units"][0].clone();
    second["uid"] = json!(2);
    second["col"] = json!(4);
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_6_04_a");
    spec["players"][0]["units"][0]["skillIndex"] = json!(0);
    spec["players"][0]["units"]
        .as_array_mut()
        .unwrap()
        .push(second);
    if egir {
        spec["players"][0]["bonds"] =
            json!({"egirShip":{"active":true,"tier":1,"count":3,"layers":0}});
    }
    let mut data = crate::resolve(&spec);
    if start_dead {
        spec["players"][0]["commandMarks"] = json!([{"uid":2,"tag":"test-mode-revive"}]);
        data["effect"]["effects"]["test-mode-revive"] = json!([
            {"bbKey":"act3autochess_band12_buff","p":{"start_dead":1,"max_respawn_cnt":0}}
        ]);
    }
    json!({"spec":spec, "data":data})
}

#[derive(Debug, Default)]
struct OpeningExits(Vec<f64>);

fn battle(f: &Value) -> Battle {
    let mut b = support::build(&f["spec"], &f["data"]).unwrap();
    b.hooks_mut()
        .on_death_context
        .on(100, false, |b, unit, _, _, _| {
            if unit == 1 {
                let time = b.time();
                b.content_mut()
                    .get_or_default::<OpeningExits>()
                    .0
                    .push(time);
            }
        });
    b
}

fn exit_times(b: &Battle) -> &[f64] {
    b.content()
        .get::<OpeningExits>()
        .map_or(&[], |x| x.0.as_slice())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mode_effects_wait_for_the_wave_even_without_a_leader_or_enemies() {
    for (egir, start_dead) in [(true, false), (false, true)] {
        let f = fixture("normal", egir, start_dead, true);
        let mut b = battle(&f);
        support::step(&mut b).unwrap();
        assert!(b.actors()[0].is_alive());
        assert!(
            !b.actors()[1].is_alive(),
            "the second piece has not landed on the first tick"
        );
        assert!(
            exit_times(&b).is_empty(),
            "mode effects cannot run on the first deployment"
        );
        for _ in 0..110 {
            support::step(&mut b).unwrap();
        }
        assert!(b.actors()[1].is_alive());
        assert!(
            exit_times(&b).is_empty(),
            "mode effects cannot run when prespawn finishes"
        );
        assert!(
            b.result.is_none(),
            "the lead-in survives an empty enemy queue"
        );
        for _ in 0..15 {
            if b.result.is_some() {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert_eq!(
            exit_times(&b).len(),
            1,
            "egir={egir} start_dead={start_dead}"
        );
        assert!(
            (exit_times(&b)[0] - 3.9).abs() <= DT,
            "{:?}",
            exit_times(&b)
        );
        assert!(
            b.actors().iter().all(|a| !a.is_enemy()),
            "no leader drives the event"
        );
        if egir {
            assert!(
                b.actors()[0]
                    .buffs()
                    .iter()
                    .any(|buff| buff.key == "bond:egir:devour")
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn without_a_lead_in_mode_effects_run_on_the_first_tick() {
    for kind in ["normal", "unite"] {
        for (egir, start_dead) in [(true, false), (false, true)] {
            let f = fixture(kind, egir, start_dead, false);
            assert!(f["spec"]["flags"]["leadIn"].is_null());
            let mut b = battle(&f);
            support::step(&mut b).unwrap();
            assert_eq!(
                exit_times(&b),
                &[0.],
                "{kind}: egir={egir} start_dead={start_dead}"
            );
        }
    }
}
