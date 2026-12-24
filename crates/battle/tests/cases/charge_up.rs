use crate::spell_field::{setup, step};
use crate::support;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::skill_cast_state::{ChargeUp, charge_up};

/// Stored charges and the unfinished bar.
type Bar = (usize, f64);

/// Before and after each cast spends its SP.
#[derive(Debug, Default)]
struct Spent(Vec<[Bar; 2]>);

fn bar(b: &Battle) -> Bar {
    (b.actors()[0].charges(), b.actors()[0].skill_points())
}

fn watch(b: &mut Battle) {
    b.content_mut().insert(Spent::default());
    b.hooks_mut().on_skill_open.on(1000, false, |b, i, _| {
        if i == 0 {
            let now = bar(b);
            b.content_mut()
                .get_or_default::<Spent>()
                .0
                .push([now, now]);
        }
    });
    b.hooks_mut().on_skill_start.on(1000, false, |b, i, _| {
        if i == 0 {
            let now = bar(b);
            let spent = &mut b.content_mut().get_or_default::<Spent>().0;
            spent.last_mut().unwrap()[1] = now;
        }
    });
}

fn hurt_caster(b: &mut Battle) {
    let hp = b.actors()[0].max_hp();
    b.actor_mut(0).set_current_hp(hp * 0.5);
}

/// A cast at full charges, then one with a single charge and part of the next bar.
fn full_and_partial(chess: &str, index: usize) -> (String, [[Bar; 2]; 2]) {
    let mut b = setup(
        support::pack(),
        Some((chess, index)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    step(&mut b, 14);
    watch(&mut b);
    let skill = b.actors()[0].skill_definition().unwrap();
    let (id, max) = (skill.id.clone(), skill.charges);
    let mut full = None;
    for _ in 0..4000 {
        hurt_caster(&mut b);
        if !b.actors()[0].active {
            let cost = b.actors()[0].current_sp_cost().unwrap();
            let (charges, sp) = bar(&b);
            let goal = if full.is_none() { max as f64 } else { 1.5 };
            let gain = goal * cost - charges as f64 * cost - sp;
            if gain > 0. {
                b.gain_skill_points(0, gain, SpSource::Init, SpGainOptions::IGNORE_LOCK);
            }
            b.activate_ready_skill(0, SkillActivation::StoredCharge);
        }
        step(&mut b, 1);
        for &row in &b.content().get::<Spent>().unwrap().0 {
            let (charges, sp) = row[0];
            if charges >= max {
                full.get_or_insert(row);
            } else if sp > 1.
                && let Some(full) = full
            {
                return (id, [full, row]);
            }
        }
    }
    panic!("{id}: {full:?}");
}

const CHARGE_UPS: [(&str, usize); 9] = [
    ("chess_char_3_02_a", 0),
    ("chess_char_3_02_a", 1),
    ("chess_char_3_02_a", 2),
    ("chess_char_4_06_a", 1),
    ("chess_char_4_09_a", 1),
    ("chess_char_4_16_a", 0),
    ("chess_char_5_11_a", 0),
    ("char_1013_chen2", 1),
    ("char_2024_chyue", 0),
];

/// A charge-up cast at full charges leaves no charge for a second cast. Most of them also clear the bar of an
/// ordinary cast; Viviana's and Chongyue's only at full charges.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_charge_up_cast_takes_every_stored_charge() {
    for (chess, index) in CHARGE_UPS {
        let (id, [full, partial]) = full_and_partial(chess, index);
        assert_eq!(full[1], (0, 0.), "{id}");
        let left = match charge_up(&id).unwrap() {
            ChargeUp::EveryCast => (0, 0.),
            ChargeUp::WhenFull => (partial[0].0 - 1, partial[0].1),
        };
        assert_eq!(partial[1], left, "{id}");
    }
}

/// Control: a skill that only stores charges (`可充能`) spends them one at a time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_ordinary_stored_charge_is_spent_alone() {
    for (chess, index) in [("chess_char_1_07_b", 0), ("chess_char_1_15_b", 0)] {
        let (id, [full, partial]) = full_and_partial(chess, index);
        assert_eq!(charge_up(&id), None, "{id}");
        assert_eq!(full[1], (full[0].0 - 1, 0.), "{id}");
        assert_eq!(partial[1], (partial[0].0 - 1, partial[0].1), "{id}");
    }
}

/// 卡涅利安 S2 at full charges runs its 25 s once: nothing is left to open it again when it ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn carnelian_does_not_reopen_when_a_charged_skill_ends() {
    let mut b = setup(
        support::pack(),
        Some(("chess_char_3_02_a", 1)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    step(&mut b, 14);
    watch(&mut b);
    b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    // The charged cast opens within a second and lasts 25 s.
    step(&mut b, 30 * 28);
    assert_eq!(b.content().get::<Spent>().unwrap().0.len(), 1);
    assert!(!b.actors()[0].active);
}
