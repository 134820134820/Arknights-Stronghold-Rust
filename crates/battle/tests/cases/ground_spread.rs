use crate::support;
use crate::trait_field::{advance, build, cast, record_tag, spec, tagged, wait_enemies};
use serde_json::{Value, json};
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::DamageType;

// The S3 spread damages the x-5 range around the attacker, ground enemies only: airborne enemies on
// those tiles take nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dminon_s3_spread_hits_ground_enemies_only() {
    use simcore_engine::engine::Buff;
    let pack = support::pack();
    let mut spec = spec(
        json!([{
            "uid": 1, "kind": "chess", "chessId": "chess_char_5_diy1_a", "row": 10, "col": 7,
            "dir": "RIGHT", "items": [], "potential": 6,
            "diy": {"charId": "char_4246_dminon", "skillIndex": 2}
        }]),
        json!({}),
    );
    spec["spawns"][0]["count"] = json!(2);
    let mut b = build(pack, &spec);
    let es = wait_enemies(&mut b, 2);
    let (walker, flyer) = (es[0], es[1]);
    b.actor_mut(walker).set_position((8., 10.));
    b.actor_mut(flyer).set_position((8., 10.));
    b.actor_mut(flyer).put({
        let mut lift = Buff::new("test:float", Value::Null);
        lift.flags = json!({"float": true});
        lift
    });
    assert!(b.actors()[flyer].is_flying() && !b.actors()[walker].is_flying());
    cast(&mut b, 0);
    // Dominion's S3 opens with a 0.83 s animation
    advance(&mut b, 1.2);
    assert!(b.actors()[0].active);
    record_tag(&mut b, "dminon:spread");
    b.deal_damage(0, DamageEvent::new(Some(walker), DamageType::Phys, 1.));
    let hit: Vec<_> = tagged(&b).into_iter().map(|(j, _)| j).collect();
    assert!(hit.contains(&walker), "{hit:?}");
    assert!(!hit.contains(&flyer), "{hit:?}");
}
