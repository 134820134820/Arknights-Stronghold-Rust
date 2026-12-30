use crate::operator_field::{advance, cast, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle, Flag};
use simcore_model::combat::DamageType;

const HAMMER: &str = "item:hammer:undeadable";

fn with_hammer(id: &str, skill: usize) -> Battle {
    scenario(id, skill, 1, None, 20, |spec| {
        spec["players"][0]["units"][0]["items"] = json!(["chess_item_3_08_e_a"]);
    })
}

fn lethal(b: &mut Battle) {
    let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 1e7));
}

#[derive(Debug, Default)]
struct Struck(Vec<usize>);

fn window(b: &Battle) -> bool {
    b.actors()[0].buffs().iter().any(|buff| buff.key == HAMMER)
}

/// How many fatal hits, each past the Hammer's window, the operator lives through.
fn hits_survived(b: &mut Battle) -> usize {
    for n in 0.. {
        lethal(b);
        if !b.actors()[0].alive {
            return n;
        }
        assert!(n < 9);
        advance(b, 30 * 9);
    }
    unreachable!()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_talent_that_answers_first_and_the_hammer_are_spent_by_one_hit() {
    // 圣聆初雪; 史尔特尔, whose last seconds end in defeat
    for id in ["chess_char_5_07_a", "chess_char_6_13_a"] {
        let mut b = with_hammer(id, 0);
        lethal(&mut b);
        assert!(b.actors()[0].alive && window(&b), "{id}");
        advance(&mut b, 30 * 12);
        assert_eq!(hits_survived(&mut b), 0, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skadi_keeps_her_revival_while_the_hammer_holds() {
    let survived = |hammer: bool| {
        let mut b = scenario("chess_char_3_11_b", 0, 1, None, 20, |spec| {
            if hammer {
                spec["players"][0]["units"][0]["items"] = json!(["chess_item_3_08_e_a"]);
            }
        });
        hits_survived(&mut b)
    };
    assert_eq!(survived(true), survived(false) + 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_change_of_form_arms_the_hammer_again() {
    let mut b = with_hammer("chess_char_3_23_a", 0);
    lethal(&mut b);
    assert!(b.actors()[0].alive && !window(&b), "the doll answers before the Hammer");
    advance(&mut b, 30 * 5);
    lethal(&mut b);
    assert!(b.actors()[0].alive && window(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_that_cannot_die_does_not_save_the_hammer() {
    // 归溟幽灵鲨 S2
    let mut b = with_hammer("chess_char_4_10_a", 1);
    cast(&mut b);
    advance(&mut b, 2);
    assert!(b.actors()[0].flag(Flag::Undeadable) || b.actors()[0].active);
    lethal(&mut b);
    assert!(b.actors()[0].alive && window(&b));
}

fn swire(module: Option<&str>) -> Vec<f64> {
    let mut b = scenario("char_1033_swire2", 0, 1, module, 20, |spec| {
        spec["flags"]["dpInit"] = json!(50);
        spec["flags"]["dpMax"] = json!(99);
        spec["flags"]["dpPerSec"] = json!(0);
    });
    let mut paid = vec![];
    let mut dp = b.available_dp(0);
    for _ in 0..3 {
        lethal(&mut b);
        assert!(b.actors()[0].alive);
        paid.push(dp - b.available_dp(0));
        advance(&mut b, 1);
        dp = b.available_dp(0);
    }
    paid
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swire_pays_three_more_each_time_with_her_third_module() {
    assert_eq!(swire(None), [5., 10., 20.]);
    assert_eq!(swire(Some("uniequip_003_swire2")), [3., 6., 9.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vina_reaches_only_the_enemies_her_allies_block() {
    let mut b = scenario("chess_char_5_14_a", 2, 6, None, 40, |spec| {
        let units = &mut spec["players"][0]["units"];
        // The ally on the enemies' way is in the talent's area, but not on a tile she attacks herself.
        units[0]["row"] = json!(10);
        units[0]["col"] = json!(7);
        units.as_array_mut().unwrap().push(
            json!({"uid":2,"kind":"chess","chessId":"chess_char_1_03_a","row":9,"col":7,"dir":"RIGHT","items":[]}),
        );
    });
    let all: Vec<_> = (0..b.actors().len()).filter(|&i| b.actors()[i].is_enemy()).collect();
    for &j in &all {
        b.reposition_enemy(j, (7.3, 9.));
    }
    advance(&mut b, 30);
    let held: Vec<_> = all.iter().copied().filter(|&j| b.actors()[j].blocker() == Some(1)).collect();
    assert!(!held.is_empty() && held.len() < all.len(), "{held:?}");
    b.content_mut().insert(Struck::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, _, _| {
        if d.source == Some(0) {
            b.content_mut().get_or_default::<Struck>().0.push(target);
        }
    });
    cast(&mut b);
    advance(&mut b, 120);
    let struck = &b.content().get::<Struck>().unwrap().0;
    assert!(!struck.is_empty());
    assert!(struck.iter().all(|j| held.contains(j)), "{struck:?} {held:?}");
}
