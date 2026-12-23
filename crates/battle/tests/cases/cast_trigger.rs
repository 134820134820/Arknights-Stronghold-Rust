// A skill is auto-cast only if its own target check finds enough targets. Even a skill whose auto-cast
// rule is "always" waits for a target in its own range, and keeps its SP meanwhile.
use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::combat::Status;
use simcore_model::skill_cast_trigger::{CastRange, CastTarget, Motion, cast_trigger};

#[test]
fn the_seven_gated_skills_read_their_own_triggers() {
    let enemies = |motion, blocked| CastTarget::Enemies {
        range: CastRange::Ability { extendable: false },
        motion,
        blocked,
    };
    for (skill, target) in [
        ("skchr_pasngr_3", enemies(Motion::Any, false)),
        ("skchr_irene_2", enemies(Motion::Ground, true)),
        ("skchr_irene_3", enemies(Motion::Any, false)),
        ("skchr_blkkgt_2", enemies(Motion::Ground, true)),
        ("skchr_blkkgt_3", enemies(Motion::Any, true)),
        ("skchr_chen3_2", enemies(Motion::Any, false)),
        ("skchr_chen_3", enemies(Motion::Ground, false)),
        (
            "skchr_archet_2",
            CastTarget::Enemies {
                range: CastRange::Ability { extendable: true },
                motion: Motion::Any,
                blocked: false,
            },
        ),
        ("skchr_thorn2_2", CastTarget::Owner),
    ] {
        let trigger = cast_trigger(skill).unwrap().unwrap();
        assert_eq!((trigger.min, trigger.target), (1, target), "{skill}");
    }
    // No trigger: the cast needs no target of its own.
    assert_eq!(cast_trigger("skchr_branch_2"), Some(None));
    assert_eq!(cast_trigger("skcom_atk_up[3]"), Some(None));
    // An unknown skill.
    assert_eq!(cast_trigger("skchr_nobody_1"), None);
}

fn battle(pack: &Pack, chess: &str) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid":1,"kind":"chess","chessId":chess,"row":10,"col":5,"dir":"RIGHT","items":[],"skillIndex":2}
    ]);
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    // The slime waits at (9, 9), out of both skill ranges.
    spec["routes"] =
        json!([{"motion":"WALK","start":[9,9],"end":[9,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":100000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    support::build(&spec, &data).unwrap()
}

fn run(b: &mut Battle, seconds: f64) {
    let end = b.time() + seconds;
    while b.time() < end {
        support::step(b).unwrap();
        assert!(
            b.result.is_none() && b.fault().is_none(),
            "{:?} {:?} t={}",
            b.result,
            b.fault(),
            b.time()
        );
    }
}

// 锏 S3 (range x-1, 35 SP by time, starting from 10) and 异客 S3 (its own range, 35 SP by time, two
// charges) both have the "always" auto-cast rule and look for a target in the skill range.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_always_row_skill_waits_with_full_sp_for_a_target_in_its_own_range() {
    let pack = support::pack();
    for chess in ["chess_char_6_14_a", "chess_char_4_24_a"] {
        let mut b = battle(pack, chess);
        // Hold the slime at (9, 9).
        let slime = loop {
            if let Some(j) = b
                .actors()
                .iter()
                .position(|a| a.key() == "enemy_1007_slime" && a.alive)
            {
                break j;
            }
            support::step(&mut b).unwrap();
        };
        assert!(b.apply_status(None, slime, StatusEvent::new(Status::Stun, 1000.)));
        run(&mut b, 80.);
        assert!(b.actors()[0].alive);
        assert_eq!(
            b.actors()[0].skill_casts(),
            0,
            "{chess}: no cast without a target"
        );
        assert_eq!(
            b.actors()[0].skill_point_ratio(),
            1.,
            "{chess}: the SP is kept"
        );
        // The slime steps next to the operator: the next poll casts.
        b.actor_mut(slime).set_position((6., 10.));
        run(&mut b, 0.5);
        assert_eq!(b.actors()[0].skill_casts(), 1, "{chess}");
        assert!(b.actors()[0].skill_point_ratio() < 1., "{chess}");
    }
}
