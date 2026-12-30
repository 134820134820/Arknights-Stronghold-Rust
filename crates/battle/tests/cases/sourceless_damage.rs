//! Damage without a source: the unit it came from lends it no damage bonus.
use crate::equipment_field;
use crate::operator_field::{advance, cast, close, enemy, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DeathReason};
use simcore_model::combat::DamageType;

#[derive(Default, Debug)]
struct Hits(Vec<(Vec<&'static str>, f64)>);

/// Records every hit on an enemy from now on.
fn record(b: &mut Battle) {
    b.hooks_mut().on_damage_applied.on(0, false, |b, j, hit, amount, _| {
        if b.actors()[j].is_enemy() {
            b.content_mut().get_or_default::<Hits>().0.push((hit.tags.clone(), amount));
        }
    });
}

/// `run` twice, the second time with unit `who` dealing double damage: the first hit tagged `tag` of each.
fn doubled(tag: &'static str, who: usize, run: impl Fn(&mut dyn FnMut(&mut Battle)) -> Battle) -> (f64, f64) {
    let first = |mul: f64| {
        let b = run(&mut |b| {
            record(b);
            let mut buff = Buff::new("test:dealt", json!({"dmgDealtMul": mul}));
            buff.persist = true;
            b.actor_mut(who).put(buff);
        });
        let hits = &b.content().get::<Hits>().expect("no hit").0;
        hits.iter().find(|(tags, _)| tags.contains(&tag)).unwrap_or_else(|| panic!("no {tag} hit in {hits:?}")).1
    };
    (first(1.), first(2.))
}

fn unboosted(cases: &[(&str, (f64, f64))]) {
    let wrong: Vec<_> = cases.iter().filter(|(_, (plain, boosted))| (plain - boosted).abs() > 1e-6).collect();
    assert!(wrong.is_empty(), "changed with their owner's damage doubled: {wrong:?}");
}

fn fight(id: &'static str, skill: usize, module: Option<&'static str>, frames: usize) -> impl Fn(&mut dyn FnMut(&mut Battle)) -> Battle {
    move |setup| {
        let mut b = scenario(id, skill, 3, module, 20, |_| {});
        setup(&mut b);
        cast(&mut b);
        advance(&mut b, frames);
        b
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sourceless_operator_damage_ignores_its_owners_damage_bonus() {
    let aosta = doubled("aosta:bleed", 0, |setup| {
        let mut b = scenario("chess_char_2_08_a", 0, 1, None, 20, |spec| {
            // out of 奥斯塔's block
            spec["routes"][0]["start"] = json!([9, 8]);
        });
        setup(&mut b);
        let e = enemy(&b);
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
        hit = b.unit_attack(0).bind(hit);
        b.deal_damage(e, hit);
        advance(&mut b, 40);
        b
    });
    let sea = doubled("mySea", 0, |setup| {
        let mut b = scenario("chess_char_6_01_a", 2, 3, None, 20, |spec| {
            // his sea spans him and one more operator, across the enemies between them
            let units = spec["players"][0]["units"].as_array_mut().unwrap();
            units.push(json!({"uid":2,"kind":"chess","chessId":"chess_char_1_06_a","row":9,"col":8,"dir":"RIGHT","items":[],"skillIndex":0}));
        });
        setup(&mut b);
        cast(&mut b);
        advance(&mut b, 300);
        b
    });
    unboosted(&[
        ("烛煌 S1", doubled("blazeAid", 0, fight("chess_char_6_02_a", 0, None, 120))),
        ("溯光星源 S3 link", doubled("link", 0, fight("chess_char_5_18_a", 2, None, 120))),
        ("引星棘刺 S2", doubled("alchemy", 0, fight("chess_char_6_01_a", 1, None, 150))),
        ("引星棘刺 S3", sea),
        ("奥斯塔", aosta),
    ]);
    // 烛煌 S2's burning ground is hers
    let (plain, boosted) = doubled("blazeGround", 0, fight("chess_char_6_02_a", 1, None, 150));
    assert!((boosted - 2. * plain).abs() < 1e-6, "S2 ground {plain} -> {boosted}");
}

fn apoptosis(b: &mut Battle, e: usize) {
    let mut gauge = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
    gauge.element = Some("apoptosis");
    b.deal_damage(e, gauge);
    assert!(b.actors()[e].buffs().iter().any(|f| f.key == "apoptosisBurst"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_module_damage_has_no_source() {
    unboosted(&[("塑心模组", doubled("elementDmg", 0, |setup| {
        let mut b = scenario("char_245_cello", 1, 1, Some("uniequip_003_cello"), 20, |_| {});
        setup(&mut b);
        let e = enemy(&b);
        apoptosis(&mut b, e);
        advance(&mut b, 40);
        b
    }))]);
}

/// 凛御银灰 S2 puts a slash on a waiting operator, who makes it when deployed.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_slash_silverash_stores_on_a_waiting_operator_has_no_source() {
    unboosted(&[("凛御银灰 S2", doubled("svash2", 1, |setup| {
        let mut b = scenario("chess_char_5_08_a", 1, 3, None, 20, |spec| {
            let mut other = spec["players"][0]["units"][0].clone();
            other["uid"] = json!(2);
            other["chessId"] = json!("chess_char_1_12_a");
            other["col"] = json!(6);
            spec["players"][0]["units"][0]["col"] = json!(5);
            spec["players"][0]["units"].as_array_mut().unwrap().push(other);
        });
        b.retreat(1, DeathReason::Retreat, false, false);
        cast(&mut b);
        advance(&mut b, 60);
        setup(&mut b);
        assert!(b.redeploy_operator(1, None, None));
        advance(&mut b, 31);
        b
    }))]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_pegasus_radiance_rider_has_no_source() {
    unboosted(&[("天马之耀", doubled("item:pegasus", 0, |setup| {
        let mut b = equipment_field::start(&equipment_field::setup("chess_char_1_07_a", &["chess_item_6_12_e_a"]));
        setup(&mut b);
        advance(&mut b, 60);
        b
    }))]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_pegasus_radiance_rider_scales_with_the_hit_it_follows() {
    let mut b = equipment_field::start(&equipment_field::setup("chess_char_1_07_a", &["chess_item_6_12_e_a"]));
    record(&mut b);
    let (e, atk) = (enemy(&b), b.actors()[0].attack());
    for scale in [1., 2.5] {
        b.deal_damage(e, crate::support::ordinary_damage(Some(0), DamageType::Arts, atk * scale));
    }
    let riders: Vec<_> = b.content().get::<Hits>().unwrap().0.iter().filter(|(tags, _)| tags.contains(&"item:pegasus")).map(|h| h.1).collect();
    assert_eq!(riders.len(), 2);
    close(riders[0], atk * 0.3);
    close(riders[1], atk * 2.5 * 0.3);
}
