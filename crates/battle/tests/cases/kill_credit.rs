//! Whose kill it is when a buff's damage kills: the source of that buff, also when the damage itself was
//! calculated without a source.
use crate::equipment_field;
use crate::operator_field::{advance, cast, enemy, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, DeathReason};
use simcore_model::combat::DamageType;

#[derive(Debug)]
struct Lethal(&'static str, Vec<Option<usize>>);

/// From now on a hit tagged `tag` kills; who each of those kills counted for.
fn lethal(b: &mut Battle, tag: &'static str) {
    b.content_mut().insert(Lethal(tag, vec![]));
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, hit| {
        let tag = b.content().get::<Lethal>().unwrap().0;
        if b.actors()[j].is_enemy() {
            hit.amount = if hit.tags.contains(&tag) { 1e9 } else { hit.amount.min(1.) };
        }
    });
    b.hooks_mut().on_enemy_death.on(0, false, |b, _, killer| {
        b.content_mut().get_mut::<Lethal>().unwrap().1.push(killer);
    });
}

fn killer(b: &Battle) -> Option<usize> {
    *b.content().get::<Lethal>().unwrap().1.first().expect("nothing died")
}

fn strike(b: &mut Battle, i: usize) {
    let mut hit = crate::support::ordinary_damage(Some(i), DamageType::True, 1.);
    hit = b.unit_attack(i).bind(hit);
    b.deal_damage(enemy(b), hit);
}

fn fill(b: &mut Battle, element: &'static str) {
    let mut gauge = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
    gauge.element = Some(element);
    b.deal_damage(enemy(b), gauge);
}

fn far(spec: &mut Value) {
    spec["routes"][0]["start"] = json!([9, 8]);
}

fn second(spec: &mut Value) {
    let mut unit = spec["players"][0]["units"][0].clone();
    unit["uid"] = json!(2);
    unit["col"] = json!(5);
    spec["players"][0]["units"].as_array_mut().unwrap().push(unit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_kill_by_a_buff_without_damage_source_is_its_owners() {
    let skill = |id, index, tag| {
        let mut b = scenario(id, index, 3, None, 20, |_| {});
        lethal(&mut b, tag);
        cast(&mut b);
        advance(&mut b, 150);
        killer(&b)
    };
    let struck = |id, tag| {
        let mut b = scenario(id, 0, 1, None, 20, far);
        lethal(&mut b, tag);
        strike(&mut b, 0);
        advance(&mut b, 40);
        killer(&b)
    };
    let cello = {
        let mut b = scenario("char_245_cello", 1, 1, Some("uniequip_003_cello"), 20, |_| {});
        lethal(&mut b, "elementDmg");
        fill(&mut b, "apoptosis");
        advance(&mut b, 40);
        killer(&b)
    };
    let pegasus = {
        let mut b = equipment_field::start(&equipment_field::setup("chess_char_1_07_a", &["chess_item_6_12_e_a"]));
        lethal(&mut b, "item:pegasus");
        advance(&mut b, 60);
        killer(&b)
    };
    let kills = [
        ("烛煌 S1", skill("chess_char_6_02_a", 0, "blazeAid")),
        ("溯光星源 S3 link", skill("chess_char_5_18_a", 2, "link")),
        ("奥斯塔", struck("chess_char_2_08_a", "aosta:bleed")),
        ("蓝毒", struck("chess_char_2_02_a", "bluep:poison")),
        ("伊桑", struck("chess_char_3_18_a", "ethan:poison")),
        ("塑心模组", cello),
        ("天马之耀", pegasus),
    ];
    let wrong: Vec<_> = kills.iter().filter(|k| k.1 != Some(0)).collect();
    assert!(wrong.is_empty(), "not their owner's kill: {wrong:?}");
}

// A second 奥斯塔 keeps the first one's bleed, and its source, going.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shared_bleed_kills_for_the_first_to_apply_it_while_he_is_on_the_field() {
    let kill = |leaves: bool| {
        let mut b = scenario("chess_char_2_08_a", 0, 1, None, 20, |spec| {
            far(spec);
            second(spec);
        });
        lethal(&mut b, "aosta:bleed");
        strike(&mut b, 0);
        strike(&mut b, 1);
        if leaves {
            b.retreat(0, DeathReason::Retreat, false, false);
        }
        advance(&mut b, 40);
        killer(&b)
    };
    assert_eq!(kill(false), Some(0));
    assert_eq!(kill(true), None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_kill_by_a_buff_nobody_is_the_source_of_is_nobodys() {
    // S2 given to an operator still waiting to be deployed
    let mut b = scenario("chess_char_5_08_a", 1, 3, None, 20, |spec| {
        second(spec);
        let units = &mut spec["players"][0]["units"];
        units[0]["col"] = json!(5);
        units[1]["col"] = json!(6);
        units[1]["chessId"] = json!("chess_char_1_12_a");
    });
    b.retreat(1, DeathReason::Retreat, false, false);
    cast(&mut b);
    advance(&mut b, 60);
    lethal(&mut b, "svash2");
    assert!(b.redeploy_operator(1, None, None));
    advance(&mut b, 30);
    assert!(b.content().get::<Lethal>().unwrap().1.is_empty());
    advance(&mut b, 1);
    assert_eq!(killer(&b), None, "stored slash");
    // the burst of a full elemental gauge
    for element in ["burn", "neural", "erosion", "apoptosis", "rampage"] {
        let mut b = scenario("chess_char_2_08_a", 0, 1, None, 20, far);
        lethal(&mut b, "burst");
        fill(&mut b, element);
        advance(&mut b, 65);
        assert_eq!(killer(&b), None, "{element} burst");
    }
    // the highland splash of 怒潮凛冬
    let mut b = scenario("chess_char_5_02_b", 0, 1, None, 20, |_| {});
    lethal(&mut b, "headb2Highland");
    advance(&mut b, 600);
    assert_eq!(killer(&b), None, "highland splash");
}
