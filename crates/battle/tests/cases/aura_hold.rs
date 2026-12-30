// An effect that lasts while a condition holds (standing in an aura, blocking, a skill on) comes and goes on the frame
// the condition does (`hold_aura_on`, `hold_block_aura_on` in aura.rs).
use super::aura::{field, pinned};
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DeathReason, SpGainOptions, SpSource, hooks::Watch};
use simcore_model::combat::DamageType;

const HODRER: &str = "chess_char_4_21_b";
const PEPE: &str = "chess_char_5_06_b";
const LETO: &str = "chess_char_1_16_b";
const SIDERO: &str = "chess_char_2_21_b";
const ASTESI: &str = "chess_char_2_18_b";
const HEYAK: &str = "chess_char_4_18_a";

fn holds(b: &Battle, j: usize, key: &str, source: usize) -> bool {
    b.actors()[j]
        .buffs()
        .iter()
        .any(|x| x.key == key && x.grants_from(source))
}

fn fell(b: &mut Battle, i: usize) {
    b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::True, 1e13));
}

/// Out of the crates' way, `e` can be blocked by a unit (the slimes start next to one).
fn clear_crates(b: &mut Battle) {
    for i in 0..b.actors().len() {
        if b.actors()[i].is_device() {
            fell(b, i);
        }
    }
}

/// Whether enemy `e` can be blocked from now on.
fn blockable(b: &mut Battle, e: usize, yes: bool) {
    b.actor_mut(e).remove("test:free");
    if !yes {
        let mut free = Buff::new("test:free", Value::Null);
        free.flags = json!({"unblockable": true});
        b.actor_mut(e).put(free);
    }
}

/// Fill unit `i`'s SP until its skill opens.
fn cast(b: &mut Battle, i: usize) {
    let end = b.time() + 20.;
    while !b.actors()[i].active {
        assert!(b.time() < end, "the skill never opened");
        let options = SpGainOptions {
            ignore_lock: true,
            silent: true,
        };
        b.gain_skill_points(i, 1000., SpSource::Init, options);
        support::step(b).unwrap();
    }
}

// 赫德雷's shelter: an ally has it on the frame it stands in range and not on the frame it is
// out; his fall ends it at once; an ally in front of him, out of range, never has them.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hodrer_aura_follows_its_range_frame_by_frame() {
    let mut b = field(support::pack(), &[(HODRER, 9, 6), (SIDERO, 9, 5), (SIDERO, 9, 7)], 1);
    let sheltered = |b: &Battle, j| holds(b, j, "protect", 0);
    support::step(&mut b).unwrap();
    let home = b.actors()[1].position();
    for round in 0..40 {
        let inside = round % 2 == 0;
        b.actor_mut(1).set_position(if inside { home } else { (11., 9.) });
        support::step(&mut b).unwrap();
        assert_eq!(sheltered(&b, 1), inside, "round {round}");
        assert!(!sheltered(&b, 2));
    }
    b.actor_mut(1).set_position(home);
    support::step(&mut b).unwrap();
    fell(&mut b, 0);
    support::step(&mut b).unwrap();
    assert!(!sheltered(&b, 1), "the aura outlived 赫德雷");
}

// 佩佩's lotus: every Guard has it from the first frame and loses it on the frame she falls or withdraws; 赫德雷's own
// shelter is untouched.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pepe_lotus_goes_with_her() {
    for withdrawn in [false, true] {
        let mut b = field(support::pack(), &[(PEPE, 9, 3), (HODRER, 9, 5), (HEYAK, 10, 5)], 1);
        support::step(&mut b).unwrap();
        assert!(holds(&b, 1, "pepe:lotus", 0));
        assert!(!holds(&b, 2, "pepe:lotus", 0), "a Caster has the Guards' lotus");
        for _ in 0..7 {
            support::step(&mut b).unwrap();
        }
        if withdrawn {
            b.retreat(0, DeathReason::Retreat, true, false);
        } else {
            fell(&mut b, 0);
        }
        support::step(&mut b).unwrap();
        assert!(!holds(&b, 1, "pepe:lotus", 0), "the lotus outlived 佩佩");
        assert!(holds(&b, 1, "protect", 1));
    }
}

// 烈夏's students are faster from the frame her skill opens to the frame it ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leto_students_are_faster_exactly_while_her_skill_is_on() {
    let mut b = field(support::pack(), &[(LETO, 9, 3), (LETO, 9, 5), (SIDERO, 9, 7)], 1);
    pinned(&mut b, 1, (4., 9.));
    cast(&mut b, 0);
    let mut frames = [0; 2];
    while b.time() < 60. && frames[0] == 0 {
        assert_eq!(holds(&b, 1, "leto:rush", 0), b.actors()[0].active, "at {}", b.time());
        assert!(!holds(&b, 2, "leto:rush", 0));
        frames[usize::from(b.actors()[0].active)] += 1;
        support::step(&mut b).unwrap();
    }
    assert!(frames[1] > 0 && frames[0] > 0, "{frames:?}");
}

// 铸铁 and 星极: an enemy takes more arts damage on every frame they block it, from the first to the last, and on no
// other; an enemy beside it that cannot be blocked never does.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blocked_enemies_are_arts_fragile_exactly_while_blocked() {
    for unit in [SIDERO, ASTESI] {
        let mut b = field(support::pack(), &[(unit, 9, 8)], 2);
        let es = pinned(&mut b, 2, (8., 9.));
        clear_crates(&mut b);
        blockable(&mut b, es[1], false);
        let mut starts = 0;
        for round in 0..200 {
            // free and blocked again, at a different phase each time
            blockable(&mut b, es[0], round % 23 < 12);
            let before = b.actors()[es[0]].blocker();
            support::step(&mut b).unwrap();
            let blocked = b.actors()[es[0]].blocker() == Some(0);
            starts += usize::from(blocked && before.is_none());
            assert_eq!(holds(&b, es[0], "artsFragile", 0), blocked, "{unit} round {round}");
            assert!(!holds(&b, es[1], "artsFragile", 0));
        }
        assert!(starts > 3, "{unit}: blocked {starts} times");
        blockable(&mut b, es[0], true);
        // An operator looks for enemies every third frame.
        for _ in 0..3 {
            support::step(&mut b).unwrap();
        }
        assert!(holds(&b, es[0], "artsFragile", 0));
        fell(&mut b, 0);
        support::step(&mut b).unwrap();
        assert!(!holds(&b, es[0], "artsFragile", 0), "{unit}: it outlived the block");
    }
}

// A strike after the block ends goes through even on the same frame.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_let_go_is_not_arts_fragile_for_the_rest_of_the_frame() {
    for unit in [SIDERO, ASTESI] {
        let mut b = field(support::pack(), &[(unit, 9, 8)], 1);
        let e = pinned(&mut b, 1, (8., 9.))[0];
        clear_crates(&mut b);
        while b.actors()[e].blocker() != Some(0) {
            support::step(&mut b).unwrap();
        }
        let strike = |b: &mut Battle| {
            let before = b.actors()[e].hp();
            b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::Arts, 1000.));
            before - b.actors()[e].hp()
        };
        let held = strike(&mut b);
        b.release_held(0);
        let free = strike(&mut b);
        assert!(!holds(&b, e, "artsFragile", 0), "{unit}");
        assert!(held > free + 1., "{unit}: {held} held, {free} let go");
    }
}

// On the frame 铸铁 takes an enemy, an operator deployed after her already strikes it fragile; one deployed before her
// struck earlier in the frame.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_new_block_counts_for_the_strikes_of_operators_deployed_later() {
    use std::{cell::Cell, rc::Rc};
    // The opening deployment goes by position, so 赫德雷 comes before her on one side and after her on the other.
    let run = |col, dir| {
        let mut b = field(support::pack(), &[(SIDERO, 9, 8), (HODRER, 9, col)], 1);
        b.face_direction(1, dir);
        let e = pinned(&mut b, 1, (8., 9.))[0];
        clear_crates(&mut b);
        // An attack interval that drifts against the search's three frames.
        let mut faster = Buff::new("test:aspd", json!({"aspd": 7.}));
        faster.persist = true;
        b.actor_mut(1).put(faster);
        let struck = Rc::new(Cell::new(None));
        let note = Rc::clone(&struck);
        b.hooks_mut().on_damage_taken.on(0, false, move |b, j, hit, _| {
            if j == e && hit.source == Some(1) {
                note.set(Some(holds(b, j, "artsFragile", 0)));
            }
        });
        let later = b.actors()[1].deployment() > b.actors()[0].deployment();
        let mut met = Vec::new();
        for round in 0..3000 {
            blockable(&mut b, e, round % 23 < 12);
            let before = b.actors()[e].blocker();
            struck.set(None);
            support::step(&mut b).unwrap();
            if before.is_none() && b.actors()[e].blocker() == Some(0) {
                met.extend(struck.get());
            }
        }
        assert!(!met.is_empty(), "no strike on the frame of a new block");
        assert!(met.iter().all(|&fragile| fragile == later), "{later}: {met:?}");
        later
    };
    assert_ne!(run(7, "RIGHT"), run(9, "LEFT"));
}

// The enemy is fragile as soon as it is blocked, before the frame is over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_block_makes_the_enemy_arts_fragile_before_the_frame_is_over() {
    use std::{cell::Cell, rc::Rc};
    let mut b = field(support::pack(), &[(SIDERO, 9, 8)], 1);
    let e = pinned(&mut b, 1, (8., 9.))[0];
    blockable(&mut b, e, false);
    clear_crates(&mut b);
    support::step(&mut b).unwrap();
    let seen = Rc::new(Cell::new(None));
    let note = Rc::clone(&seen);
    b.hooks_mut().on_blocked.on(-100, false, move |b, _, j| {
        note.set(Some(holds(b, j, "artsFragile", 0)));
    });
    blockable(&mut b, e, true);
    for _ in 0..3 {
        support::step(&mut b).unwrap();
    }
    assert_eq!(seen.get(), Some(true));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn black_fog_stays_where_it_was_laid() {
    const FOG: &str = "enemy_2048_smgrd";
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = [(1, 2), (2, 6)]
        .map(|(uid, col)| {
            json!({"uid": uid, "potential": 6, "cultivate": 3, "kind": "chess", "chessId": SIDERO, "row": 9, "col": col, "dir": "RIGHT", "items": []})
        })
        .to_vec()
        .into();
    spec["spawns"] = json!([{"time": 0, "enemyKey": FOG, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({FOG: {"stats": {"maxHp": 1e7, "atk": 0}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let e = loop {
        support::step(&mut b).unwrap();
        if let Some(e) = b.actors().iter().position(|a| a.key() == FOG && a.is_alive() && !a.is_hidden()) {
            break e;
        }
        assert!(b.time() < 30.);
    };
    let fogged = |b: &mut Battle, at: Option<(f64, f64)>| {
        if let Some(at) = at {
            b.actor_mut(e).set_position(at);
        }
        support::step(b).unwrap();
        [0, 1].map(|i| b.actors()[i].buffs().iter().any(|v| v.key == "ab:blackFog"))
    };
    assert_eq!(fogged(&mut b, None), [false, false]);
    assert_eq!(fogged(&mut b, Some((2., 9.))), [true, false]);
    assert_eq!(fogged(&mut b, Some((9., 9.))), [true, false]);
    assert_eq!(fogged(&mut b, Some((5., 9.))), [true, true]);
    b.actor_mut(1).set_position((7., 9.));
    assert_eq!(fogged(&mut b, None), [true, false]);
    b.actor_mut(1).set_position((6., 9.));
    fell(&mut b, e);
    assert_eq!(fogged(&mut b, None), [true, true]);
}

// What new content may write. An effect that follows HP: left to `hold_aura` or a plain listener of every
// frame it is right; with a `hold_aura_on` that does not name HP it comes late, and only the audit says so.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_aura_that_promises_too_much_is_a_fault_of_the_audited_battle() {
    fn wounded(b: &mut Battle) {
        let hurt = b.actors()[0].hp() < 0.5 * b.actors()[0].max_hp();
        b.lease_on(if hurt { &[0] } else { &[] }, "test:wounded", 0, 1., || json!({"atkPct": 1.}));
    }
    let run = |install: fn(&mut Battle), audited: bool| -> Result<bool, String> {
        let mut b = field(support::pack(), &[(SIDERO, 9, 3)], 1);
        pinned(&mut b, 1, (8., 9.));
        clear_crates(&mut b);
        install(&mut b);
        b.audit(audited);
        for _ in 0..10 {
            support::step(&mut b)?;
        }
        // Injured already, so the second wound changes nothing but the amount.
        let part = 0.3 * b.actors()[0].max_hp();
        for _ in 0..2 {
            b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, part));
            support::step(&mut b)?;
        }
        Ok(holds(&b, 0, "test:wounded", 0))
    };
    let plain: fn(&mut Battle) = |b| {
        b.hooks_mut().on_tick.on(0, false, |b, _| wounded(b));
    };
    for right in [plain, |b| b.hold_aura(0, wounded)] {
        assert_eq!(run(right, false), Ok(true));
        assert_eq!(run(right, true), Ok(true));
    }
    let wrong: fn(&mut Battle) = |b| b.hold_aura_on(0, Watch::ANYONE, wounded);
    assert_eq!(run(wrong, false), Ok(false));
    let fault = run(wrong, true).unwrap_err();
    assert!(fault.contains("depends on more than it watches") && fault.contains("aura_hold.rs"), "{fault}");
}
