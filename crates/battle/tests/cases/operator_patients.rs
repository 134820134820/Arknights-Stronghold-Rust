use crate::attack_field::{board_spec, build_board, cast, field, op, step};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};

// ---- skills that choose an ally by a rule of their own ----

#[derive(Debug, Default)]
struct Healed(Option<usize>);

const FIRST: &str = "chess_char_1_06_a";
const SECOND: &str = "chess_char_4_02_a";

fn at(id: &str, row: i32, col: i32) -> Value {
    let mut u = op(id, 0, col);
    u["row"] = json!(row);
    u
}

fn holds(b: &Battle, j: usize, key: &str) -> bool {
    b.actors()[j].buffs().iter().any(|f| f.key == key)
}

/// The caster at (9,3) with its skill ready, allies 1 and 2 at (10,4) and (9,4) (1 deployed first) held at the given HP ratios.
/// Returns the first of them it heals or that `seen` reports, None if that takes more than 40 s.
fn patient(
    caster: &str,
    skill: usize,
    ratios: [f64; 2],
    seen: impl Fn(&Battle, usize) -> bool,
) -> Option<usize> {
    let mut b = field(vec![op(caster, skill, 3), at(FIRST, 10, 4), at(SECOND, 9, 4)], 11, 1);
    assert!(b.actors()[1].deployment() < b.actors()[2].deployment());
    b.hooks_mut()
        .on_heal
        .observe_all(1000, false, |b, source, target, _, _| {
            if source == Some(0) && (1..=2).contains(&target) {
                b.content_mut()
                    .get_or_default::<Healed>()
                    .0
                    .get_or_insert(target);
            }
        });
    for _ in 0..40 * 30 {
        for (j, ratio) in [(1, ratios[0]), (2, ratios[1])] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        b.gain_skill_points(0, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        if !b.actors()[0].active {
            b.activate_ready_skill(0, SkillActivation::Explicit);
        }
        step(&mut b, 1);
        let healed = b.content().get::<Healed>().and_then(|h| h.0);
        if let Some(j) = healed.or_else(|| (1..=2).find(|&j| seen(&b, j))) {
            return Some(j);
        }
    }
    None
}

// HP ratios are compared in thousandths, then by the order of creation: 0.5008 and 0.5002 tie, so the ally
// created first is taken; 0.5001 and 0.4999 do not. 遥's talents, 刺玫 and 哈洛德 S2, 琳琅诗怀雅 S1, 归溟幽灵鲨 S1.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skill_patients_compare_hp_ratios_in_thousandths() {
    for (caster, skill, key) in [
        ("chess_char_6_11_a", 1, "haruka:bubble"),
        ("chess_char_1_15_a", 0, ""),
        ("chess_char_2_10_a", 1, ""),
        ("char_1033_swire2", 0, ""),
    ] {
        let first = |ratios| patient(caster, skill, ratios, |b, j| holds(b, j, key));
        assert_eq!(first([0.5008, 0.5002]), Some(1), "{caster}");
        assert_eq!(first([0.5001, 0.4999]), Some(2), "{caster}");
    }
}

// 归溟幽灵鲨 S1 swaps HP ratios with the lowest ally beside her.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn specter_swaps_with_the_first_of_two_allies_in_one_thousandth() {
    for (ratios, expected) in [([0.5008, 0.5002], 1), ([0.5001, 0.4999], 2)] {
        let mut b = field(
            vec![op("chess_char_4_10_a", 0, 3), at(FIRST, 10, 4), at(SECOND, 9, 4)],
            11,
            1,
        );
        assert!(b.actors()[1].deployment() < b.actors()[2].deployment());
        for (j, ratio) in [(0, 0.9), (1, ratios[0]), (2, ratios[1])] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        cast(&mut b);
        step(&mut b, 60);
        let swapped: Vec<_> = (1..=2).filter(|&j| b.actors()[j].hp_ratio() > 0.8).collect();
        assert_eq!(swapped, [expected]);
    }
}

// Control: 缇缇 S2 compares the exact HP ratio, so a gap inside one thousandth decides.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_wards_see_a_gap_inside_a_thousandth() {
    let first = |ratios| patient("char_4056_titi", 1, ratios, |b, j| holds(b, j, "titi:ward"));
    assert_eq!(first([0.5008, 0.5002]), Some(2));
    assert_eq!(first([0.5002, 0.5008]), Some(1));
}

// 琳琅诗怀雅 S1 leaves an ally at exactly 70% alone.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swire_leaves_an_ally_at_exactly_seventy_percent() {
    let first = |ratio| patient("char_1033_swire2", 0, [1., ratio], |_, _| false);
    assert_eq!(first(0.7), None);
    assert_eq!(first(0.6999), Some(2));
}

// S2's fireball ignores HP: ground units first, the latest deployed of them.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_fireballs_go_to_the_latest_deployed_allies() {
    let mut spec = board_spec(
        vec![
            op("char_1020_reed2", 1, 3),
            at(FIRST, 9, 4),
            at(SECOND, 10, 4),
            at("chess_char_1_20_a", 9, 5),
            at("chess_char_2_12_b", 10, 5),
        ],
        "enemy_1007_slime",
        11,
        1,
    );
    // Units land one after another.
    spec["flags"]["leadIn"] = json!(3.9);
    let mut b = build_board(spec);
    step(&mut b, 150);
    assert!((0..5).all(|j| b.in_current_range(0, j)));
    let mut order: Vec<_> = (0..5).collect();
    order.sort_by_key(|&j| b.actors()[j].deployment());
    let landed = |j: usize| b.actors()[j].deployed_at();
    assert!(landed(order[2]) < landed(order[3]));
    for &j in &order[..3] {
        let max = b.actors()[j].max_hp();
        b.actor_mut(j).set_current_hp(max * 0.3);
    }
    cast(&mut b);
    step(&mut b, 20);
    for (n, &j) in order.iter().enumerate() {
        assert_eq!(holds(&b, j, "reed2:fireball:1"), n >= 3, "{order:?} {j}");
    }
}

// 琴柳 plants the banner at her own feet when she is the lowest.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saileach_plants_her_banner_on_herself_when_she_is_the_lowest() {
    for (hers, holder) in [(0.3, 0), (0.9, 1)] {
        let mut b = field(vec![op("char_479_sleach", 1, 3), op(FIRST, 0, 4)], 11, 1);
        for (j, ratio) in [(0, hers), (1, 0.6)] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        cast(&mut b);
        step(&mut b, 75);
        assert!(holds(&b, holder, "sleach:s2:1"), "{hers}");
    }
}
