// 失重 is one shared state that holds a single stack, whoever gives it: 安洁莉娜 S3, 霍尔海雅's talent
// or 予愿安洁莉娜's talent. Each giver keeps its own key; the override group says who holds the state.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff, DamageEvent, MASS_LOSS};
use simcore_model::combat::DamageType;

const SLIME: &str = "enemy_1007_slime";
const HEYAK: &str = "chess_char_4_18_a";

/// The crate stage with `units` and `count` slimes (1e7 HP, no attack) at 0 s; units get 1e9 HP.
pub(super) fn field(pack: &Pack, units: &[(&str, i64, i64)], count: u32) -> Battle {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = units
        .iter()
        .enumerate()
        .map(|(i, &(chess, row, col))| {
            json!({"uid": i + 1, "potential": 6, "cultivate": 3, "kind": "chess", "chessId": chess, "row": row, "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": SLIME, "count": count, "interval": 0.1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({SLIME: {"stats": {"maxHp": 1e7, "atk": 0}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    for i in 0..units.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    b
}

/// Step until `n` slimes are out; pin each at `at` (x, y) for good. Their indices.
pub(super) fn pinned(b: &mut Battle, n: usize, at: (f64, f64)) -> Vec<usize> {
    for _ in 0..30 * 10 {
        support::step(b).unwrap();
        let out: Vec<usize> = (0..b.actors().len())
            .filter(|&i| b.actors()[i].key() == SLIME && b.actors()[i].is_alive())
            .collect();
        if out.len() == n {
            for &i in &out {
                let mut hold = Buff::new("test:hold", Value::Null);
                hold.persist = true;
                hold.flags = json!({"noMove": true});
                b.actor_mut(i).put(hold);
                b.actor_mut(i).set_position(at);
            }
            return out;
        }
    }
    panic!("the slimes never came");
}

fn group_buffs(b: &Battle, j: usize) -> Vec<String> {
    b.actors()[j]
        .buffs()
        .iter()
        .filter(|x| x.override_group == Some(MASS_LOSS))
        .map(|x| x.key.clone())
        .collect()
}

fn give(key: &str, source: Option<usize>) -> Buff {
    let mut buff = Buff::new(key, json!({"massFlat": -1}));
    buff.source = source;
    buff
}

// Two givers over one enemy: the first to add holds the state, the second adds nothing; the first stopping hands it
// over on the second's next look; either giver only ever removes its own.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mass_loss_has_one_holder_and_hands_over_when_it_ends() {
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    let (a, c) = (Some(0), Some(1));
    // both want it: a looks first and holds it
    b.lease_aura(
        [e],
        "a:w",
        Some(MASS_LOSS),
        a,
        |_, _| true,
        || give("a:w", a),
    );
    b.lease_aura(
        [e],
        "c:w",
        Some(MASS_LOSS),
        c,
        |_, _| true,
        || give("c:w", c),
    );
    assert_eq!(group_buffs(&b, e), ["a:w"]);
    assert_eq!(
        b.override_holder(e, MASS_LOSS).map(|(k, _)| k.to_owned()),
        Some("a:w".into())
    );
    // c stops wanting: a's stays
    b.lease_aura(
        [e],
        "c:w",
        Some(MASS_LOSS),
        c,
        |_, _| false,
        || give("c:w", c),
    );
    assert_eq!(group_buffs(&b, e), ["a:w"]);
    // a stops: gone; c, still wanting, takes it on its next look
    b.lease_aura(
        [e],
        "a:w",
        Some(MASS_LOSS),
        a,
        |_, _| false,
        || give("a:w", a),
    );
    assert!(group_buffs(&b, e).is_empty());
    b.lease_aura(
        [e],
        "c:w",
        Some(MASS_LOSS),
        c,
        |_, _| true,
        || give("c:w", c),
    );
    assert_eq!(group_buffs(&b, e), ["c:w"]);
    // a, wanting again, waits behind c
    b.lease_aura(
        [e],
        "a:w",
        Some(MASS_LOSS),
        a,
        |_, _| true,
        || give("a:w", a),
    );
    assert_eq!(group_buffs(&b, e), ["c:w"]);
    // a giver of the same key but another source does not take away the holder's
    b.lease_aura(
        [e],
        "c:w",
        Some(MASS_LOSS),
        Some(7),
        |_, _| false,
        || give("c:w", Some(7)),
    );
    assert_eq!(group_buffs(&b, e), ["c:w"]);
}

// 霍尔海雅 over an enemy another giver holds: she adds none; once that one ends she gives hers on the next frame.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heyak_takes_the_mass_loss_over_after_the_holder_ends() {
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 10, 6)], 1);
    let e = pinned(&mut b, 1, (8., 10.));
    let e = e[0];
    let mut other = give("aglna2:weightless:9", Some(9)).in_group(MASS_LOSS);
    other.persist = true;
    // the other giver came first: whatever 霍尔海雅 had given as the slime walked in goes
    b.actor_mut(e).remove("heyak:weightless");
    b.actor_mut(e).put(other);
    for _ in 0..30 {
        support::step(&mut b).unwrap();
        assert_eq!(group_buffs(&b, e), ["aglna2:weightless:9"]);
    }
    b.actor_mut(e).remove("aglna2:weightless:9");
    support::step(&mut b).unwrap();
    assert_eq!(group_buffs(&b, e), ["heyak:weightless"]);
    assert_eq!(
        b.actors()[e]
            .buffs()
            .iter()
            .find(|x| x.key == "heyak:weightless")
            .unwrap()
            .source,
        Some(0)
    );
}

// The giver dies: its 失重 goes with it, another giver's on another enemy stays, and that giver then takes the
// first enemy too.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mass_loss_goes_with_its_giver_and_leaves_the_others() {
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 10, 6)], 2);
    let es = pinned(&mut b, 2, (8., 10.));
    let (held, theirs) = (es[0], es[1]);
    let mut other = give("aglna2:weightless:9", Some(9)).in_group(MASS_LOSS);
    other.persist = true;
    b.actor_mut(theirs).remove("heyak:weightless");
    b.actor_mut(theirs).put(other);
    for _ in 0..10 {
        support::step(&mut b).unwrap();
    }
    assert_eq!(group_buffs(&b, held), ["heyak:weightless"]);
    assert_eq!(group_buffs(&b, theirs), ["aglna2:weightless:9"]);
    b.deal_damage(0, DamageEvent::new(None, DamageType::True, 1e13));
    support::step(&mut b).unwrap();
    assert!(!b.actors()[0].is_alive());
    assert!(
        group_buffs(&b, held).is_empty(),
        "霍尔海雅's 失重 outlived her"
    );
    assert_eq!(group_buffs(&b, theirs), ["aglna2:weightless:9"]);
    // the other giver (a lease that wants every enemy) now takes the first enemy as well
    b.lease_aura(
        [held, theirs],
        "aglna2:weightless:9",
        Some(MASS_LOSS),
        None,
        |_, _| true,
        || give("aglna2:weightless:9", Some(9)),
    );
    assert_eq!(group_buffs(&b, held), ["aglna2:weightless:9"]);
    assert_eq!(group_buffs(&b, theirs), ["aglna2:weightless:9"]);
}

// pulse_aura: a target's clock starts as it enters (first pulse `first` later, then every `interval`); leaving forgets
// it, so a return starts afresh; the aura off forgets every clock. Each emitter keeps its own clock on a target, and
// two owners' auras of one name are apart.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_pulse_clock_starts_on_entering_and_afresh_on_a_return() {
    use simcore_engine::engine::AuraClock;
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0), (HEYAK, 11, 1)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    let clock = |em: usize| AuraClock {
        first: if em == 0 { 0.5 } else { 0.25 },
        interval: 1.,
    };
    let pulse = |b: &mut Battle, owner: usize, now: f64, inside: Option<&[(usize, usize)]>| {
        b.pulse_aura(owner, "test:aura", now, inside, clock)
    };
    let one = [(0, e)];
    assert!(pulse(&mut b, 0, 0., Some(&one)).is_empty());
    assert_eq!(pulse(&mut b, 0, 0.5, Some(&one)), [(0, e)]);
    assert!(pulse(&mut b, 0, 1.0, Some(&one)).is_empty());
    assert_eq!(pulse(&mut b, 0, 1.5, Some(&one)), [(0, e)]);
    // leaves at 1.6, back at 1.7: first pulse 0.5 s after the return, not on the old beat (2.5)
    assert!(pulse(&mut b, 0, 1.6, Some(&[])).is_empty());
    assert!(pulse(&mut b, 0, 1.7, Some(&one)).is_empty());
    assert!(pulse(&mut b, 0, 2.1, Some(&one)).is_empty());
    assert_eq!(pulse(&mut b, 0, 2.2, Some(&one)), [(0, e)]);
    // off, then on again: afresh
    assert!(pulse(&mut b, 0, 2.3, None).is_empty());
    assert!(pulse(&mut b, 0, 2.4, Some(&one)).is_empty());
    assert_eq!(pulse(&mut b, 0, 2.9, Some(&one)), [(0, e)]);
    // a second emitter (a token) on the same target: its own clock, in `inside` order
    let two = [(0, e), (1, e)];
    assert!(pulse(&mut b, 0, 3.0, Some(&two)).is_empty());
    assert_eq!(pulse(&mut b, 0, 3.25, Some(&two)), [(1, e)]);
    assert!(pulse(&mut b, 0, 3.5, Some(&two)).is_empty());
    assert_eq!(pulse(&mut b, 0, 3.9, Some(&two)), [(0, e)]);
    // the other owner's aura of the same name keeps apart
    assert!(pulse(&mut b, 1, 3.9, Some(&[(1, e)])).is_empty());
    assert_eq!(pulse(&mut b, 1, 4.15, Some(&[(1, e)])), [(1, e)]);
}

const SKGOAT: &str = "chess_char_1_19_a";

// 地灵 S2's aura: pulses sluggish on an enemy in range at once and then every `interval`; a
// target-free enemy (here untargetable) is out of it, and on its return it pulses again at once; 地灵 down, the aura
// goes with her.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skgoat_aura_pulses_on_entry_skips_target_free_and_ends_with_her() {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid": 1, "potential": 6, "cultivate": 3, "kind": "chess", "chessId": SKGOAT, "row": 10, "col": 5, "dir": "RIGHT", "items": [], "skillIndex": 1}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": SLIME, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({SLIME: {"stats": {"maxHp": 1e7, "atk": 0}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let e = pinned(&mut b, 1, (5., 9.))[0];
    let sluggish = |b: &Battle| b.actors()[e].buffs().iter().any(|x| x.key == "sluggish");
    let fill = |b: &mut Battle| {
        b.gain_skill_points(
            0,
            1000.,
            SpSource::Init,
            SpGainOptions {
                ignore_lock: true,
                silent: true,
            },
        )
    };
    while !b.actors()[0].active {
        assert!(b.time() < 10., "S2 never started");
        fill(&mut b);
        support::step(&mut b).unwrap();
    }
    assert!(sluggish(&b), "no pulse as the aura began");
    // untargetable for a while: out of the aura, so once the last pulse's sluggish runs out none comes; back, it
    // pulses at once
    let mut free = Buff::new("test:free", Value::Null);
    free.flags = json!({"untargetable": true});
    free.left = 3.;
    b.actor_mut(e).put(free);
    let freed = b.time();
    while b.actors()[e].buffs().iter().any(|x| x.key == "test:free") {
        support::step(&mut b).unwrap();
        if b.time() > freed + 1. && b.actors()[e].buffs().iter().any(|x| x.key == "test:free") {
            assert!(
                !sluggish(&b),
                "a pulse on an untargetable enemy at {}",
                b.time()
            );
        }
    }
    assert!(sluggish(&b), "no pulse on its return");
    // she goes down: no more pulses
    b.deal_damage(0, DamageEvent::new(None, DamageType::True, 1e13));
    let fell = b.time();
    for _ in 0..30 * 6 {
        support::step(&mut b).unwrap();
        assert!(
            b.time() < fell + 1. || !sluggish(&b),
            "a pulse after 地灵 fell"
        );
    }
}

fn keyed(b: &Battle, j: usize, key: &str) -> Vec<Option<usize>> {
    b.actors()[j]
        .buffs()
        .iter()
        .filter(|x| x.key == key)
        .map(|x| x.source)
        .collect()
}

// Without an override group each source holds its own instance of one key; one stopping takes only
// its own.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_lease_without_group_is_one_instance_per_source() {
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    let (a, c) = (Some(0), Some(1));
    for _ in 0..2 {
        b.lease_aura([e], "k", None, a, |_, _| true, || give("k", a));
        b.lease_aura([e], "k", None, c, |_, _| true, || give("k", c));
    }
    assert_eq!(keyed(&b, e, "k"), [a, c]);
    b.lease_aura([e], "k", None, a, |_, _| false, || give("k", a));
    assert_eq!(keyed(&b, e, "k"), [c]);
    b.lease_aura([e], "k", None, c, |_, _| false, || give("k", c));
    assert!(keyed(&b, e, "k").is_empty());
}

// lease_strongest: the stronger grant holds, the weaker waits behind it with no end and takes over the moment the
// stronger is withdrawn; a grant is made once, not again while held.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_strongest_lease_hands_over_to_the_waiting_grant() {
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    let m = |v: f64| move |_: &Battle, _: usize| json!({"defFlat": v});
    b.lease_strongest([e], "s", 0, 10., |_, _| true, m(10.));
    b.lease_strongest([e], "s", 1, 20., |_, _| true, m(20.));
    b.lease_strongest([e], "s", 1, 20., |_, _| true, m(20.));
    assert_eq!(keyed(&b, e, "s"), [Some(1)]);
    assert!(
        b.actors()[e]
            .buffs()
            .iter()
            .any(|x| x.key == "s" && x.grants_from(0) && x.left.is_infinite())
    );
    b.lease_strongest([e], "s", 1, 20., |_, _| false, m(20.));
    assert_eq!(keyed(&b, e, "s"), [Some(0)]);
    b.lease_strongest([e], "s", 0, 10., |_, _| false, m(10.));
    assert!(keyed(&b, e, "s").is_empty());
}

// lease_timed_status: the status stays while wanted and goes on the frame it is not, unless another grant of it
// lasts longer than the lease keeps it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_timed_status_lease_ends_on_the_frame_unless_outlasted() {
    use simcore_model::combat::Status;
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    let held = |b: &Battle| {
        b.actors()[e]
            .buffs()
            .iter()
            .any(|x| x.key == Status::Sluggish.key())
    };
    for _ in 0..10 {
        b.lease_timed_status(0, [e], Status::Sluggish, |_, _| true);
        support::step(&mut b).unwrap();
        assert!(held(&b));
    }
    b.lease_timed_status(0, [e], Status::Sluggish, |_, _| false);
    assert!(!held(&b));
    // another grant of 5 s outlasts the lease
    b.lease_timed_status(0, [e], Status::Sluggish, |_, _| true);
    b.status(0, e, Status::Sluggish, 5.);
    b.lease_timed_status(0, [e], Status::Sluggish, |_, _| false);
    assert!(held(&b));
}

// A buff that lasts as long as its aura has no lifetime, so resistance has nothing to shorten: the target holds the one
// instance from entering to leaving.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_target_that_resists_keeps_the_status_of_an_aura_it_stands_in() {
    use simcore_model::combat::Status;
    #[derive(Debug, Default)]
    struct Given(u32);
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    b.actor_mut(e).put(Buff::new("test:resist", json!({"statusResistance": 0.8})));
    b.hooks_mut().on_before_status.on(0, false, |b, _, _, event| {
        b.content_mut().get_or_default::<Given>().0 += u32::from(event.status == Status::Stun);
    });
    b.hold_aura(0, move |b| b.lease_timed_status(0, [e], Status::Stun, |_, _| true));
    for _ in 0..10 {
        support::step(&mut b).unwrap();
        assert!(b.actors()[e].buffs().iter().any(|x| x.key == Status::Stun.key()));
    }
    assert_eq!(b.content().get::<Given>().unwrap().0, 1);
}

// Additions rank with their sign (the smaller cut holds), some effects by a value of their own, and a scaler of
// the final value not at all (the first one holds). Whoever holds, the other waits.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn grants_take_turns_in_order() {
    use simcore_engine::engine::Grant;
    let pack = support::pack();
    let mut b = field(pack, &[(HEYAK, 11, 0)], 1);
    let e = pinned(&mut b, 1, (10., 9.))[0];
    let mut holder = |first: Grant, second: Grant| {
        for (source, grant) in [(0, first), (1, second)] {
            b.lease_strongest([e], "s", source, grant, |_, _| true, |_, _| json!({"aspd": grant.value}));
        }
        let held = keyed(&b, e, "s");
        let first_out = held[0].unwrap();
        b.lease_strongest([e], "s", first_out, 0., |_, _| false, |_, _| Value::Null);
        assert_eq!(keyed(&b, e, "s"), [Some(1 - first_out)]);
        b.actor_mut(e).remove("s");
        held
    };
    assert_eq!(holder((-20.).into(), (-10.).into()), [Some(1)]);
    assert_eq!(holder((-10.).into(), (-20.).into()), [Some(0)]);
    assert_eq!(holder(Grant::ranked(-10., 10.), Grant::ranked(-20., 20.)), [Some(1)]);
    assert_eq!(holder(Grant::unranked(0.2), Grant::unranked(0.5)), [Some(0)]);
}
