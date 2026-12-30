//! Rules of single enemies' talents and shots, each on the one-lane board.
use crate::attack_field::{board_spec, build_board, defender, step};
use crate::summon_field::enemies;
use serde_json::{Value, json};
use simcore_engine::engine::{DamagePath, Battle, Buff, RedeployCost};
use simcore_model::combat::{DamageType, Status};

/// A hit on an operator: frame, source, target, raw amount, whether it was a basic attack.
#[derive(Clone, Copy, Debug)]
struct Hit {
    frame: u32,
    from: Option<usize>,
    to: usize,
    amount: f64,
    attack: bool,
    sp: bool,
}

#[derive(Debug, Default)]
struct Log {
    hits: Vec<Hit>,
    injuries: Vec<u32>,
}

fn frame(b: &Battle) -> u32 {
    (b.time() * 30.).round() as u32
}

fn lasting(key: &str, mods: Value, flags: Value) -> Buff {
    let mut buff = Buff::new(key, mods);
    buff.persist = true;
    if !flags.is_null() {
        buff.flags = flags;
    }
    buff
}

/// Pawns at the columns `cols` of row 9 that hardly die, block well and deal nothing, against `count` of `key` that
/// cannot walk, just entered at column `col`. Returns the enemies.
fn board(key: &str, cols: &[i32], col: i32, count: usize, stats: Value) -> (Battle, Vec<usize>) {
    let mut spec = board_spec(cols.iter().map(|&c| defender(c)).collect(), key, col, count);
    spec["enemyOverrides"][key]["stats"] = stats;
    let mut b = build_board(spec);
    b.hooks_mut().on_damage_hit.on(-10_000, false, |b, j, d| {
        if !b.actors()[j].is_enemy() && !d.cancel {
            let hit = Hit { frame: frame(b), from: d.source, to: j, amount: d.amount, attack: d.is_attack(), sp: !d.no_sp };
            b.content_mut().get_or_default::<Log>().hits.push(hit);
        }
    });
    b.hooks_mut().on_element_hit.on(-10_000, false, |b, j, _| {
        if !b.actors()[j].is_enemy() {
            let now = frame(b);
            b.content_mut().get_or_default::<Log>().injuries.push(now);
        }
    });
    for j in 0..cols.len() {
        b.actor_mut(j).put(lasting("test:tank", json!({"hpFlat": 1e9, "atkMul": 0, "blockCnt": 3}), Value::Null));
    }
    while enemies(&b).len() < count {
        step(&mut b, 1);
    }
    let found = enemies(&b);
    for &i in &found {
        b.actor_mut(i).put(lasting("test:hold", Value::Null, json!({"noMove": true})));
    }
    (b, found)
}

fn hits(b: &Battle) -> Vec<Hit> {
    b.content().get::<Log>().map_or_else(Vec::new, |log| log.hits.clone())
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn until(b: &mut Battle, frames: u32, ready: impl Fn(&Battle) -> bool) {
    for _ in 0..frames {
        if ready(b) {
            return;
        }
        step(b, 1);
    }
    panic!("nothing in {frames} frames");
}

const EEL: &str = "enemy_9037_aceel_2";

/// The basic attacks of an eel that raises its shield and is then blocked, before its first Discharge.
fn eel_attacks(key: &str) -> Vec<Hit> {
    let (mut b, found) = board(key, &[6], 10, 1, json!({"maxHp": 1e7}));
    until(&mut b, 90, |b| has(b, found[0], "reg:shield"));
    b.actor_mut(found[0]).set_position((6., 9.));
    let end = b.time() + 19.;
    while b.time() < end {
        step(&mut b, 1);
    }
    hits(&b).into_iter().filter(|h| h.attack).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_the_first_eel_waits_out_its_boosted_attack() {
    let gap = |key| {
        let hits = eel_attacks(key);
        hits[1].frame - hits[0].frame
    };
    assert!((190..=194).contains(&gap("enemy_9037_aceel")), "{}", gap("enemy_9037_aceel"));
    assert!((149..=153).contains(&gap(EEL)), "{}", gap(EEL));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn eel_charge_leaves_with_the_operator() {
    let (mut b, _) = board(EEL, &[6], 6, 1, json!({"maxHp": 1e7}));
    until(&mut b, 1500, |b| hits(b).iter().filter(|h| h.attack).count() == 3);
    b.knock_out(0);
    assert!(b.redeploy_home(0, RedeployCost::Free));
    b.actor_mut(0).put(lasting("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}), Value::Null));
    until(&mut b, 600, |b| hits(b).iter().filter(|h| h.attack).count() == 4);
    let raw: Vec<f64> = hits(&b).iter().filter(|h| h.attack).map(|h| h.amount / 750.).collect();
    let bonus = |k: usize| (raw[k] * 100.).round() / 100.;
    assert_eq!((bonus(1), bonus(2), bonus(3)), (1.2, 1.4, 1.), "{raw:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jazzman_keeps_its_lasso_through_a_moment_of_cover() {
    let survives = |offset: usize| {
        let (mut b, found) = board("enemy_10034_cnvsax", &[6], 6, 1, json!({"maxHp": 1e7}));
        let i = found[0];
        until(&mut b, 300, |b| has(b, i, "ab:channel"));
        step(&mut b, 60 + offset);
        b.actor_mut(i).put(lasting("test:free", Value::Null, json!({"unblockable": true})));
        let mut covered = false;
        for _ in 0..4 {
            step(&mut b, 1);
            covered |= b.actors()[i].stealthed();
        }
        b.actor_mut(i).remove("test:free");
        for _ in 0..4 {
            step(&mut b, 1);
            covered |= b.actors()[i].stealthed();
        }
        assert!(covered);
        has(&b, i, "ab:channel")
    };
    let kept = (0..9).filter(|&k| survives(k)).count();
    assert!((3..9).contains(&kept), "{kept} of 9");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn parrot_is_levitated_only_once_it_is_down() {
    let (mut b, found) = board("enemy_10045_parrot", &[6], 9, 1, json!({"maxHp": 1e7}));
    let i = found[0];
    assert!(b.actors()[i].is_flying());
    assert!(!b.status(0, i, Status::Levitate, 1.));
    assert!(b.status(0, i, Status::Stun, 1.));
    step(&mut b, 1);
    assert!(!b.actors()[i].is_flying());
    assert!(b.status(0, i, Status::Levitate, 1.));
}

const CRSHD: &str = "enemy_10097_crshd";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn designer_shield_ignores_its_own_column() {
    let (mut b, found) = board(CRSHD, &[6], 9, 1, json!({"maxHp": 1e7, "def": 0}));
    let i = found[0];
    let mut hurt = |x: f64| {
        b.actor_mut(i).set_position((x, 9.));
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        hit.path = DamagePath::Melee;
        b.deal_damage(i, hit).round()
    };
    assert_eq!((hurt(6.4), hurt(6.6), hurt(4.)), (1000., 200., 1000.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn designers_share_one_pulse_a_second_from_the_block() {
    for count in [1, 2] {
        let (mut b, found) = board(CRSHD, &[6], 9, count, json!({"maxHp": 1e7}));
        step(&mut b, 25);
        for &i in &found {
            b.actor_mut(i).set_position((6., 9.));
        }
        until(&mut b, 10, |b| found.iter().all(|&i| b.actors()[i].blocker() == Some(0)));
        let start = frame(&b);
        step(&mut b, 100);
        let pulses: Vec<u32> = b.content().get::<Log>().unwrap().injuries.iter().map(|&t| t - start).collect();
        assert_eq!(pulses.len(), 3, "{count}: {pulses:?}");
        assert!(pulses.iter().zip([30, 60, 90]).all(|(&t, want)| t.abs_diff(want) <= 2), "{count}: {pulses:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn translator_counts_hits_without_a_source() {
    let (mut b, found) = board("enemy_10081_mpplai", &[6], 9, 1, json!({}));
    let i = found[0];
    for k in 0..4 {
        assert!(!has(&b, i, "ab:change"), "{k}");
        b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::Phys, 100.));
    }
    assert!(has(&b, i, "ab:change"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pompeii_burn_has_no_source_and_gives_no_sp() {
    let (mut b, _) = board("enemy_1050_lslime", &[6], 8, 1, json!({"maxHp": 1e7}));
    until(&mut b, 300, |b| hits(b).iter().any(|h| h.attack));
    step(&mut b, 280);
    let burns: Vec<Hit> = hits(&b).into_iter().filter(|h| !h.attack).collect();
    assert!(burns.len() > 25, "{burns:?}");
    assert!(burns.iter().all(|h| h.from.is_none() && !h.sp && h.amount == 20.), "{burns:?}");
    assert!(burns.windows(2).all(|w| w[1].frame - w[0].frame <= 11), "{burns:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lfkght_does_not_weaken_a_hidden_operator() {
    for flags in [json!({"camou": true}), json!({"untargetable": true}), Value::Null] {
        let (mut b, _) = board("enemy_1104_lfkght", &[6, 4], 9, 1, json!({"maxHp": 1e7}));
        b.actor_mut(0).put(lasting("test:tank", json!({"hpFlat": 1e9, "atkMul": 5}), flags.clone()));
        b.actor_mut(1).put(lasting("test:tank", json!({"hpFlat": 1e9}), Value::Null));
        until(&mut b, 900, |b| (0..2).any(|j| has(b, j, "reg:weaken")));
        assert_eq!(has(&b, 0, "reg:weaken"), flags.is_null(), "{flags}");
        assert_eq!(has(&b, 1, "reg:weaken"), !flags.is_null(), "{flags}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlasrt_shoots_across_the_whole_field() {
    let (mut b, _) = board("enemy_1183_mlasrt", &[4], 10, 1, json!({"maxHp": 1e7, "rangeRadius": 3}));
    step(&mut b, 30 * 24);
    let hits = hits(&b);
    assert!(hits.iter().filter(|h| h.attack).count() >= 3, "{hits:?}");
    assert!(hits.iter().any(|h| !h.attack), "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tidmag_bolt_bursts_on_whoever_is_there_as_it_lands() {
    for key in ["enemy_1161_tidmag", "enemy_1162_magmot"] {
        let scene = || {
            // The last one deployed, 0's neighbour in range, is the bolt's target.
            let (mut b, found) = board(key, &[5, 4, 6], 8, 1, json!({"maxHp": 1e7}));
            b.actor_mut(1).set_position((2., 2.));
            b.actor_mut(found[0]).set_position((7.9, 9.));
            b
        };
        let mut plain = scene();
        until(&mut plain, 300, |b| !hits(b).is_empty());
        let land = hits(&plain)[0].frame;
        let struck = |b: &Battle| hits(b).iter().map(|h| (h.to, h.attack)).collect::<Vec<_>>();
        assert_eq!(struck(&plain), [(2, true), (0, true)], "{key}");

        let swapped = |fall: bool| {
            let mut b = scene();
            while frame(&b) < land - 3 {
                step(&mut b, 1);
            }
            b.actor_mut(0).set_position((2., 3.));
            b.actor_mut(1).set_position((6., 10.));
            if fall {
                b.knock_out(2);
            }
            step(&mut b, 6);
            struck(&b)
        };
        assert_eq!(swapped(false), [(2, true), (1, true)], "{key}");
        assert_eq!(swapped(true), [(1, true)], "{key}");
    }
}

fn smoke_cast(key: &str, col: i32, count: usize) {
    #[derive(Default, Debug)]
    struct Trace {
        dice: std::cell::RefCell<Vec<u32>>,
        impacts: Vec<(u32, usize, bool)>,
    }
    let (mut b, foes) = board(key, &[5, 6], 12, 1, json!({"maxHp": 1e7}));
    b.actor_mut(foes[0]).set_position((col as f64, 9.));
    b.content_mut().get_or_default::<Trace>();
    b.lower_accuracy(|b, _, _| {
        let mut dice = b.content().get::<Trace>().unwrap().dice.borrow_mut();
        dice.push(frame(b));
        f64::from(u8::from(dice.len() == 1))
    });
    b.hooks_mut().on_damage_landing.from_unit(foes[0], 0, false, |b, _, j, d, _| {
        if !b.actors()[j].is_enemy() {
            let hit = (frame(b), j, d.cancel && d.missed);
            b.content_mut().get_or_default::<Trace>().impacts.push(hit);
        }
    });
    until(&mut b, 500, |b| b.content().get::<Trace>().unwrap().impacts.len() >= count);
    let trace = b.content().get::<Trace>().unwrap();
    let dice = trace.dice.borrow();
    assert_eq!(dice.len(), 1, "{trace:?}");
    assert!(dice[0] < trace.impacts[0].0, "{trace:?}");
    assert!(trace.impacts.iter().all(|&(_, _, missed)| missed), "{trace:?}");
    if count == 2 {
        assert_ne!(trace.impacts[0].1, trace.impacts[1].1, "{trace:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn winbom_keeps_the_die_for_all_three_sprays() {
    smoke_cast("enemy_1385_winbom", 7, 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wdrrl_cross_inherits_the_first_blow() {
    smoke_cast("enemy_1320_wdrrl_2", 5, 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tidmag_burst_keeps_the_bolt_die() {
    for key in ["enemy_1161_tidmag", "enemy_1162_magmot"] {
        smoke_cast(key, 8, 2);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chghmr_rolls_as_power_hit_starts() {
    smoke_cast("enemy_1406_chghmr", 5, 1);
}

fn line_after_replacement(key: &str, col: i32) {
    let (mut b, found) = board(key, &[6], col, 1, json!({"maxHp": 1e7}));
    let i = found[0];
    until(&mut b, 900, |b| has(b, i, "ab:channel"));
    let start = frame(&b);
    until(&mut b, 200, |b| hits(b).iter().any(|h| h.frame > start && !h.attack));
    let cut = frame(&b);
    b.knock_out(0);
    assert!(b.redeploy_home(0, RedeployCost::Free));
    step(&mut b, 35);
    assert!(!hits(&b).iter().any(|h| h.frame > cut && !h.attack), "{key} {:?}", hits(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lasso_does_not_move_to_the_next_deployment() {
    line_after_replacement("enemy_10034_cnvsax", 6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn death_eye_does_not_move_to_the_next_deployment() {
    line_after_replacement("enemy_1275_dwlock_2", 7);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn orphaned_cross_keeps_the_cast_and_its_landing_area() {
    for key in ["enemy_1161_tidmag", "enemy_1162_magmot"] {
        let (mut b, found) = board(key, &[5, 4, 6], 8, 2, json!({"maxHp": 1e7}));
        let i = found[0];
        b.actor_mut(found[1]).set_position((12., 9.));
        b.actor_mut(i).set_position((7.9, 9.));
        let atk = b.actors()[i].attack();
        let mut flying = false;
        for _ in 0..300 {
            step(&mut b, 1);
            b.edit_projectiles(|p| {
                flying |= p.source == Some(i);
                true
            });
            if flying { break; }
        }
        assert!(flying);
        #[derive(Default, Debug)]
        struct Bolt(Vec<(usize, Option<usize>, bool, f64)>);
        b.hooks_mut().on_damage_hit.on(0, false, move |b, j, d| {
            if d.credit == Some(i) && d.is_attack() {
                b.content_mut().get_or_default::<Bolt>().0.push((j, d.source, d.off_target, d.amount));
            }
        });
        b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::True, 1e9));
        assert!(!b.actors()[i].alive);
        step(&mut b, 30);
        let struck = &b.content_mut().get_or_default::<Bolt>().0;
        assert_eq!(struck, &[(2, None, false, atk), (0, None, true, atk)], "{key}");
    }
}
