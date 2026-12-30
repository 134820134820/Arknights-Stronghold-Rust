use crate::healing_field::{build, spec, step, unit};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::Battle;

// ---- heals that pick their own patients ----

#[derive(Debug, Default)]
struct Picked(Option<usize>);

fn pick(b: &mut Battle, j: usize) {
    b.content_mut()
        .get_or_default::<Picked>()
        .0
        .get_or_insert(j);
}

fn picked(b: &Battle) -> Option<usize> {
    b.content().get::<Picked>().and_then(|p| p.0)
}

/// Step until the first pick is recorded, holding units 1 and 2 at the given HP ratios before every step.
fn first_pick(b: &mut Battle, ratios: [f64; 2], mut each_step: impl FnMut(&mut Battle)) -> usize {
    for _ in 0..30 * 30 {
        if let Some(j) = picked(b) {
            return j;
        }
        for (j, ratio) in [(1, ratios[0]), (2, ratios[1])] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        each_step(b);
        step(b);
    }
    panic!("nothing picked by {}", b.time());
}

const TARAXA: &str = "chess_char_3_06_a";

/// 风絮 with S2 at (10,3) facing right, two allies ahead of her (unit 1 deployed before unit 2);
/// unit 2 optionally blocks fliers. Returns the main target of her first S2 attack, after her own
/// target ordering.
fn taraxa_s2_main_target(ratios: [f64; 2], second_blocks_fliers: bool) -> usize {
    use simcore_engine::engine::{Buff, SkillActivation, SpGainOptions, SpSource};
    let pack = support::pack();
    let mut b = build(
        pack,
        &spec(json!([
            unit(1, TARAXA, 10, 3, 1),
            unit(2, "chess_char_1_06_a", 10, 4, 0),
            unit(3, "chess_char_4_02_a", 10, 5, 0)
        ])),
    );
    step(&mut b);
    assert_eq!(b.actors()[0].key(), TARAXA);
    for j in [1, 2] {
        assert!(b.in_current_range(0, j), "{j} out of range");
    }
    if second_blocks_fliers {
        let mut fly = Buff::new("test:block_fly", Value::Null);
        fly.flags = json!({"blockFly": true});
        b.actor_mut(2).put(fly);
    }
    b.hooks_mut()
        .on_before_attack
        .on(-1000, false, |b, i, targets, _, _| {
            if i == 0
                && b.actors()[0].active
                && let Some(&j) = targets.first()
            {
                pick(b, j);
            }
        });
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    first_pick(&mut b, ratios, |b| {
        if !b.actors()[0].active {
            b.activate_ready_skill(0, SkillActivation::Explicit);
        }
    })
}

// 风絮 S2 compares HP ratios in buckets of 0.1. 58% and 52% share bucket 5, so the tie goes to the ally
// created first though the other is lower.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_s2_main_target_compares_hp_ratios_in_tenths() {
    assert_eq!(taraxa_s2_main_target([0.58, 0.52], false), 1);
}

// Control: 58% and 48% are in buckets 5 and 4, so the lower one is the main target.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_s2_main_target_takes_a_lower_tenth_first() {
    assert_eq!(taraxa_s2_main_target([0.58, 0.48], false), 2);
}

// Allies able to block fliers are ranked first, before the HP ratio is compared: an ally blocking
// fliers at 90% comes before a ground ally at 30%.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_s2_main_target_prefers_an_ally_blocking_fliers() {
    assert_eq!(taraxa_s2_main_target([0.3, 0.9], true), 2);
    assert_eq!(taraxa_s2_main_target([0.3, 0.9], false), 1);
}

#[derive(Debug, Default)]
struct SplashHeals(Vec<(f64, usize)>);

/// 风絮 with S2 at (10,3) facing right; her main target (unit 1, 30%) at (10,5) and three allies around it at
/// (10,4), (9,5), (10,6), created in that order and held at the given HP ratios. Returns the allies her first S2
/// attack splashes, by unit index (2, 3, 4).
fn taraxa_s2_splash(ratios: [f64; 3]) -> Vec<usize> {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    let pack = support::pack();
    let mut b = build(
        pack,
        &spec(json!([
            unit(1, TARAXA, 10, 3, 1),
            unit(2, "chess_char_1_10_a", 10, 5, 0),
            unit(3, "chess_char_1_06_a", 10, 4, 0),
            unit(4, "chess_char_4_07_a", 9, 5, 0),
            unit(5, "chess_char_1_20_a", 10, 6, 0)
        ])),
    );
    step(&mut b);
    assert!(b.in_current_range(0, 1));
    let seq = |j: usize| b.actors()[j].deployment();
    assert!(seq(2) < seq(3) && seq(3) < seq(4), "creation order");
    b.hooks_mut()
        .on_heal
        .observe_all(1000, false, |b, source, target, _, _| {
            if source == Some(0) {
                let t = b.time();
                b.content_mut()
                    .get_or_default::<SplashHeals>()
                    .0
                    .push((t, target));
            }
        });
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    for _ in 0..30 * 30 {
        if let Some(heals) = b.content().get::<SplashHeals>()
            && let Some(&(first, main)) = heals.0.first()
        {
            assert_eq!(main, 1);
            // The splashes fly at 5 tiles a second from her, at most 1.42 tiles away; her next attack comes later.
            for _ in 0..10 {
                step(&mut b);
            }
            let heals = b.content().get::<SplashHeals>().unwrap();
            assert!(heals.0.iter().all(|h| h.1 != 1 || h.0 == first));
            let mut splashed: Vec<_> = heals.0.iter().filter(|h| h.1 != 1).map(|h| h.1).collect();
            splashed.sort_unstable();
            return splashed;
        }
        for (j, ratio) in [(1, 0.3), (2, ratios[0]), (3, ratios[1]), (4, ratios[2])] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        if !b.actors()[0].active {
            b.activate_ready_skill(0, SkillActivation::Explicit);
        }
        step(&mut b);
    }
    panic!("no S2 heal by {}", b.time());
}

// The splash takes the 2 allies with the lowest HP ratio, compared in thousandths:
// 0.5008, 0.5002 and 0.5005 share bucket 500, so the two created first are splashed.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_s2_splash_compares_hp_ratios_in_thousandths() {
    assert_eq!(taraxa_s2_splash([0.5008, 0.5002, 0.5005]), vec![2, 3]);
}

// Control: lower buckets are splashed before the allies created earlier.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_s2_splash_takes_lower_buckets_first() {
    assert_eq!(taraxa_s2_splash([0.52, 0.51, 0.4995]), vec![3, 4]);
}

const TOCKA: &str = "chess_char_5_25_a";

/// 冻河 at (10,3) with two allies (unit 1 deployed before unit 2) in range; her automatic S2 marks one, whose skill is
/// then filled so the trigger fires her talent. Returns whom that talent heals.
fn tocka_talent_heals(ratios: [f64; 2]) -> usize {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let pack = support::pack();
    let mut b = build(
        pack,
        &spec(json!([
            unit(1, TOCKA, 10, 3, 1),
            unit(2, "chess_char_1_06_a", 10, 4, 0),
            unit(3, "chess_char_4_02_a", 10, 5, 2)
        ])),
    );
    step(&mut b);
    assert_eq!(b.actors()[0].key(), TOCKA);
    for j in [1, 2] {
        assert!(b.in_current_range(0, j), "{j} out of range");
    }
    b.hooks_mut()
        .on_heal
        .observe_all(1000, false, |b, source, target, _, _| {
            if source == Some(0) {
                pick(b, target);
            }
        });
    let marked = |b: &Battle| {
        [1, 2].into_iter().find(|&j| {
            b.actors()[j]
                .buffs()
                .iter()
                .any(|f| f.key == "tocka:s2:trigger")
        })
    };
    first_pick(&mut b, ratios, |b| {
        if let Some(j) = marked(b) {
            b.gain_skill_points(j, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        }
    })
}

// 冻河's talent heal compares HP ratios in buckets of 0.001, then creation order. 0.5008 and 0.5002
// share bucket 500, so the ally created first is healed.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_talent_heal_ties_go_to_the_ally_created_first() {
    assert_eq!(tocka_talent_heals([0.5008, 0.5002]), 1);
    assert_eq!(tocka_talent_heals([0.5, 0.5]), 1);
}

// Control: a lower bucket still comes first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_talent_heals_the_lower_hp_ratio_first() {
    assert_eq!(tocka_talent_heals([0.5001, 0.4999]), 2);
    assert_eq!(tocka_talent_heals([0.4999, 0.5001]), 1);
}

const LUMEN: &str = "chess_char_4_06_a";

/// Target of the first S3 heal when an ally has an abnormal status.
fn lumen_s3_abnormal_target(ratios: [f64; 2]) -> usize {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource, StatusEvent};
    use simcore_model::combat::Status;
    let pack = support::pack();
    let mut b = build(
        pack,
        &spec(json!([
            unit(1, LUMEN, 10, 3, 2),
            unit(2, "chess_char_1_06_a", 10, 4, 0),
            unit(3, "chess_char_4_02_a", 10, 5, 0)
        ])),
    );
    step(&mut b);
    assert_eq!(b.actors()[0].key(), LUMEN);
    for j in [1, 2] {
        assert!(b.in_current_range(0, j), "{j} out of range");
        b.apply_status(None, j, StatusEvent::new(Status::Stun, 1000.));
    }
    b.hooks_mut()
        .on_before_attack
        .on(-1000, false, |b, i, targets, skill, _| {
            if i == 0
                && skill
                && let Some(&j) = targets.first()
            {
                pick(b, j);
            }
        });
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    first_pick(&mut b, ratios, |b| {
        if !b.actors()[0].active {
            b.activate_ready_skill(0, SkillActivation::Explicit);
        }
    })
}

// 流明 S3 picks among allies with an abnormal status by HP ratio in buckets of 0.001, then creation
// order. 0.5008 and 0.5002 tie, so the ally created first is chosen.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumen_s3_abnormal_target_compares_hp_ratios_in_thousandths() {
    assert_eq!(lumen_s3_abnormal_target([0.5008, 0.5002]), 1);
}

// Control: 0.5001 and 0.4999 fall in different buckets, so the lower one is chosen.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumen_s3_abnormal_target_takes_a_lower_bucket_first() {
    assert_eq!(lumen_s3_abnormal_target([0.5001, 0.4999]), 2);
}

fn lumen_treats(skill: usize, own: f64, ratio: f64) -> (bool, usize) {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource, StatusEvent};
    use simcore_model::combat::Status;
    let mut b = build(
        support::pack(),
        &spec(json!([
            unit(1, LUMEN, 10, 3, skill),
            unit(2, "chess_char_4_02_a", 10, 4, 0)
        ])),
    );
    step(&mut b);
    let hold = |b: &mut Battle| {
        for (j, ratio) in [(0, own), (1, ratio)] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
    };
    hold(&mut b);
    b.apply_status(None, 1, StatusEvent::new(Status::Stun, 1000.));
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..90 {
        hold(&mut b);
        step(&mut b);
    }
    (
        !b.actors()[1].has_catalogue_status("stun"),
        b.actors()[0].skill_rounds(),
    )
}

// S3 neither treats nor spends a round on an unhurt ally under a status.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumen_s3_leaves_an_unhurt_ally_under_a_status() {
    let (cleansed, full) = lumen_treats(2, 1., 1.);
    assert!(!cleansed);
    let (cleansed, left) = lumen_treats(2, 1., 0.5);
    assert!(cleansed);
    assert_eq!(left, full - 1);
}

// S2 takes hurt allies only. The charge-up cleanses whom she heals; it does not add patients.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumen_s2_charge_up_adds_no_unhurt_patient() {
    assert!(!lumen_treats(1, 0.5, 1.).0);
    assert!(lumen_treats(1, 0.5, 0.5).0);
}

/// A HEAL_FREE ally takes no place among the patients: the heal goes to the next one.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_heal_free_ally_takes_no_heal_target() {
    use simcore_engine::engine::Buff;
    let mut b = build(
        support::pack(),
        &spec(json!([
            unit(1, TARAXA, 10, 3, 1),
            unit(2, "chess_char_1_06_a", 10, 4, 0),
            unit(3, "chess_char_4_02_a", 10, 5, 0)
        ])),
    );
    step(&mut b);
    for (j, ratio) in [(1, 0.2), (2, 0.6)] {
        let max = b.actors()[j].max_hp();
        b.actor_mut(j).set_current_hp(max * ratio);
    }
    assert_eq!(b.injured_allies_in_range(0), [1, 2]);
    let mut sickle = Buff::new("test:heal_free", Value::Null);
    sickle.persist = true;
    sickle.flags = json!({"healFree": true});
    b.actor_mut(1).put(sickle);
    assert_eq!(b.injured_allies_in_range(0), [2]);
}
