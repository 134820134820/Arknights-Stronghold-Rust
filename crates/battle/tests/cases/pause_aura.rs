use crate::support;
use crate::trait_field::{advance, build, cast, slime_speed, spec, unit, wait_enemies};
use serde_json::{Value, json};
use simcore_engine::engine::Battle;

#[derive(Debug, Default)]
struct Slugs(Vec<(usize, f64)>);

// S2 applies Sluggish (0.8 s) to each enemy in range the moment it is covered, then every 1.7 s.
// Every enemy keeps its own phase from that moment.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skgoat_s2_pauses_each_enemy_on_its_own_period() {
    use simcore_model::combat::Status;
    let pack = support::pack();
    let mut spec = spec(json!([unit(1, "chess_char_1_19_a", 10, 7, 1)]), json!({}));
    spec["routes"][0]["start"] = json!([10, 9]);
    spec["spawns"][0]["count"] = json!(2);
    slime_speed(&mut spec, 0.01, 0.);
    let mut b = build(pack, &spec);
    let es = wait_enemies(&mut b, 2);
    let (near, late) = (es[0], es[1]);
    b.actor_mut(near).set_position((8., 10.));
    b.actor_mut(late).set_position((0., 0.));
    support::step(&mut b).unwrap();
    assert!(b.in_current_range(0, near) && !b.in_current_range(0, late));
    b.hooks_mut()
        .on_status_applied
        .on(-1000, false, |b, source, j, event, _| {
            if source == Some(0) && event.status == Status::Sluggish {
                let t = b.time();
                b.content_mut().get_or_default::<Slugs>().0.push((j, t));
            }
        });
    cast(&mut b, 0);
    let start = loop {
        support::step(&mut b).unwrap();
        if b.actors()[0].active {
            break b.time();
        }
    };
    advance(&mut b, 1.0);
    b.actor_mut(late).set_position((8., 10.));
    let entered = b.time();
    advance(&mut b, 4.0);
    let slugs = b.content().get::<Slugs>().map_or(vec![], |s| s.0.clone());
    let times = |j| {
        slugs
            .iter()
            .filter(|&&(k, _)| k == j)
            .map(|&(_, t)| t)
            .collect::<Vec<_>>()
    };
    let (a, z) = (times(near), times(late));
    assert!(a.len() >= 3 && z.len() >= 3, "{a:?} {z:?}");
    assert!((a[0] - start).abs() < 0.05, "{a:?} from {start}");
    assert!((z[0] - entered).abs() < 0.05, "{z:?} from {entered}");
    for w in a.windows(2).chain(z.windows(2)) {
        assert!((w[1] - w[0] - 1.7).abs() < 0.05, "{a:?} {z:?}");
    }
    // the sluggish itself lasts 0.8 s
    let left = b.actors()[near]
        .buffs()
        .iter()
        .find(|x| x.key == "sluggish")
        .map(|x| x.left);
    assert!(left.is_none_or(|l| l <= 0.8 + 1e-9));
}

// The pauses last her trait's seconds (1.2 with the module) plus her talent's (0.13 at E2).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skgoat_s2_pauses_last_as_long_as_her_trait_and_talent_say() {
    use simcore_model::combat::Status;
    for (chess, expected) in [("chess_char_1_19_a", 0.8), ("chess_char_1_19_b", 1.33)] {
        let mut spec = spec(json!([unit(1, chess, 10, 7, 1)]), json!({}));
        spec["routes"][0]["start"] = json!([10, 9]);
        spec["spawns"][0]["count"] = json!(1);
        slime_speed(&mut spec, 0.01, 0.);
        let mut b = build(support::pack(), &spec);
        let e = wait_enemies(&mut b, 1)[0];
        b.actor_mut(e).set_position((8., 10.));
        support::step(&mut b).unwrap();
        b.hooks_mut().on_status_applied.on(-1000, false, |b, source, j, event, _| {
            if source == Some(0) && event.status == Status::Sluggish {
                let duration = event.duration;
                b.content_mut().get_or_default::<Slugs>().0.push((j, duration));
            }
        });
        cast(&mut b, 0);
        advance(&mut b, 4.);
        let slugs = &b.content().get::<Slugs>().unwrap().0;
        assert!(slugs.len() >= 2 && slugs.iter().all(|s| (s.1 - expected).abs() < 1e-9), "{chess}: {slugs:?}");
    }
}

// An untargetable enemy in range gets no pause and loses the one it had; it pauses at once when it
// becomes targetable again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skgoat_s2_skips_a_target_free_enemy_and_pauses_it_when_it_returns() {
    use simcore_model::combat::Status;
    let pack = support::pack();
    let mut spec = spec(json!([unit(1, "chess_char_1_19_a", 10, 7, 1)]), json!({}));
    spec["routes"][0]["start"] = json!([10, 9]);
    spec["spawns"][0]["count"] = json!(1);
    slime_speed(&mut spec, 0.01, 0.);
    let mut b = build(pack, &spec);
    let e = wait_enemies(&mut b, 1)[0];
    b.actor_mut(e).set_position((8., 10.));
    let mut free = simcore_engine::engine::Buff::new("test:free", Value::Null);
    free.persist = true;
    free.flags = json!({"untargetable": true});
    b.actor_mut(e).put(free);
    support::step(&mut b).unwrap();
    b.hooks_mut()
        .on_status_applied
        .on(-1000, false, |b, source, j, event, _| {
            if source == Some(0) && event.status == Status::Sluggish {
                let t = b.time();
                b.content_mut().get_or_default::<Slugs>().0.push((j, t));
            }
        });
    cast(&mut b, 0);
    advance(&mut b, 2.5);
    let slugs = |b: &Battle| {
        b.content().get::<Slugs>().map_or(vec![], |s| {
            s.0.iter()
                .filter(|&&(j, _)| j == e)
                .map(|&(_, t)| t)
                .collect::<Vec<_>>()
        })
    };
    assert!(
        slugs(&b).is_empty(),
        "a target-free enemy was paused: {:?}",
        slugs(&b)
    );
    b.actor_mut(e).remove("test:free");
    let back = b.time();
    advance(&mut b, 0.5);
    let first = slugs(&b).first().copied();
    assert!(
        first.is_some_and(|t| (t - back).abs() < 0.05),
        "{first:?} after {back}"
    );
}
