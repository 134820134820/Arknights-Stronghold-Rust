use crate::support;
use crate::trait_field::{advance, build, record_tag, spec, tagged, unit, wait_enemies};
use serde_json::{Value, json};
use simcore_engine::engine::{Flag, StatusEvent};
use simcore_model::combat::{DamageType, Status};

#[derive(Debug, Default)]
struct Elements(Vec<&'static str>);

// The 炎 power tier draws one of five elements; the fifth is rampage.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yan_six_rider_fifth_element_is_rampage() {
    let pack = support::pack();
    let spec = spec(
        json!([unit(1, "chess_char_1_14_a", 10, 3, 0)]),
        json!({"yanShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}),
    );
    let mut b = build(pack, &spec);
    let es = wait_enemies(&mut b, 1);
    b.hooks_mut()
        .on_element_hit
        .on(-1000, false, |b, _, event| {
            if event.tags.contains(&"bond:yan") {
                if let Some(element) = event.element {
                    b.content_mut().get_or_default::<Elements>().0.push(element);
                }
                event.cancel = true;
            }
        });
    for _ in 0..2000 {
        b.deal_damage(es[0], crate::support::ordinary_damage(Some(0), DamageType::Phys, 1.));
    }
    let seen = b
        .content()
        .get::<Elements>()
        .map_or(vec![], |e| e.0.clone());
    assert!(seen.len() >= 1900, "riders: {}", seen.len());
    assert!(!seen.contains(&"necrosis"));
    for kind in ["neural", "erosion", "burn", "apoptosis", "rampage"] {
        let share = seen.iter().filter(|&&e| e == kind).count() as f64 / seen.len() as f64;
        assert!((share - 0.2).abs() < 0.04, "{kind}: {share}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_channels_repeated_flame_hits_after_yan_strategy_swap() {
    let mut spec = spec(
        json!([unit(1, "chess_char_1_14_a", 10, 3, 0)]),
        json!({"yanShip": {"active": true, "tier": 2, "count": 6}}),
    );
    spec["players"][0]["bondEffectOverrides"]["bondeffect_yan_2"] = json!("bondeffect_yan");
    spec["spawns"][0]["count"] = json!(1);
    let mut b = build(support::pack(), &spec);
    record_tag(&mut b, "flame");
    // The channel reaches one tile around her: the enemy comes under her.
    let es = wait_enemies(&mut b, 1);
    let under = b.actors().iter().find(|a| a.key() == "enemy_9012_acloon").unwrap().position();
    b.reposition_enemy(es[0], under);
    advance(&mut b, 20.);
    let flyer = b
        .actors()
        .iter()
        .find(|a| a.key() == "enemy_9012_acloon")
        .expect("Yan strategy should summon the flyer");
    assert_eq!(flyer.skill_casts(), 1);
    assert!(flyer.active);
    assert!(
        tagged(&b).len() >= 2,
        "channel should keep damaging the target"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_skill_keys_stay_local_to_its_enemy_record() {
    use simcore_model::unit_content::SkillCast;

    let mut def = support::pack().effects()["synergies"]["yanShip"]["summon"].clone();
    for id in ["Skill", "Skill_2"] {
        assert!(SkillCast::of_skill(id, &Value::Null, 0.).is_err());
        def["skill"]["id"] = json!(id);
        let record = json!({"definition": def});
        let unit = simcore_units::from_data(&record, "map").unwrap();
        assert!(unit.skill.unwrap().cast.is_ok());
    }
    def["enemyRecord"]["skills"] = json!([{"prefabKey": "unknown_channel"}]);
    let record = json!({"definition": def});
    let err = simcore_units::from_data(&record, "map").err().unwrap();
    assert!(err.contains("missing channel"), "{err}");
}

/// Seat 0 holds six of `bond` at no layers, seat 1 three at `layers`; both fight on one field.
fn shared_field(bond: &str, chess: &str, layers: Option<u32>) -> simcore_engine::engine::Battle {
    let mut spec = spec(
        json!([unit(1, chess, 10, 3, 0)]),
        json!({bond: {"active": true, "tier": 2, "count": 6, "layers": 0}}),
    );
    if bond == "siracusaShip" {
        spec["players"][0]["bondEffectOverrides"]["bondeffect_siracusa"] =
            json!("bondeffect_siracusa_2");
    }
    if let Some(layers) = layers {
        spec["kind"] = json!("unite");
        spec["rect"]["c1"] = json!(18);
        spec["flags"]["layerGainsEnabled"] = json!(false);
        let mut other = spec["players"][0].clone();
        other["playerId"] = json!("ai_1");
        other["seat"] = json!(1);
        other["colOffset"] = json!(8);
        other["units"] = json!([unit(2, chess, 9, 3, 0)]);
        other["bonds"] = json!({bond: {"active": true, "tier": 1, "count": 3, "layers": layers}});
        spec["players"].as_array_mut().unwrap().push(other);
    }
    build(support::pack(), &spec)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn burst_recovery_reads_the_most_layers_on_the_field() {
    let p = &support::pack().effects()["effects"]["bondeffect_yan_2"];
    let p = p.as_array().unwrap().iter().find(|b| b["bbKey"] == "act3autochess_bond_eff_yan[enemy]").unwrap();
    let v = |key: &str| p["p"][format!("ep_break_recover_speed_{key}")].as_f64().unwrap();
    let speed = |layers: f64| {
        let raw = v("base") + v("per_stack") * layers;
        1. + if v("max") > 0. { raw.min(v("max")) } else { raw }
    };
    let burst = |layers| {
        let mut b = shared_field("yanShip", "chess_char_1_14_a", layers);
        let e = wait_enemies(&mut b, 1)[0];
        let mut gauge = crate::support::ordinary_damage(None, DamageType::Element, 1e6);
        gauge.element = Some("burn");
        b.deal_damage(e, gauge);
        let start = b.time();
        assert!(b.actors()[e].flag(Flag::BurstLock));
        while b.actors()[e].flag(Flag::BurstLock) {
            support::step(&mut b).unwrap();
        }
        b.time() - start
    };
    let near = |got: f64, want: f64| assert!((got - want).abs() < 0.08, "expected {want}, got {got}");
    near(burst(None), 10. / speed(0.));
    near(burst(Some(100)), 10. / speed(100.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn siracusa_pulses_read_the_most_layers_on_the_field() {
    let mut b = shared_field("siracusaShip", "chess_char_2_08_a", Some(120));
    let e = wait_enemies(&mut b, 3)[0];
    record_tag(&mut b, "bond:siracusa");
    for status in [Status::Stun, Status::Cold] {
        b.apply_status(None, e, StatusEvent::new(status, 5.));
    }
    advance(&mut b, 2.);
    let hits = tagged(&b);
    assert_eq!(hits.iter().filter(|h| h.0 == e).count(), 2, "{hits:?}");
    let lost = b.actors()[e].max_hp() - b.actors()[e].hp();
    let each = 1400. + 12. * 120.;
    assert!((lost / each).fract().min(1. - (lost / each).fract()) < 1e-6, "{lost} in blows of {each}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flame_uses_centre_distance() {
    let mut spec = spec(
        json!([unit(1, "chess_char_1_14_a", 10, 3, 0)]),
        json!({"yanShip": {"active": true, "tier": 2, "count": 6}}),
    );
    spec["players"][0]["bondEffectOverrides"]["bondeffect_yan_2"] = json!("bondeffect_yan");
    spec["spawns"][0]["count"] = json!(2);
    let mut b = build(support::pack(), &spec);
    record_tag(&mut b, "flame");
    let es = wait_enemies(&mut b, 2);
    let under = b.actors().iter().find(|a| a.key() == "enemy_9012_acloon").unwrap().position();
    for (i, j) in es.iter().copied().enumerate() {
        b.reposition_enemy(j, (under.0 + i as f64 * 1.05, under.1));
        let mut pin = simcore_engine::engine::Buff::new("test:pin", json!({}));
        pin.flags = json!({"noMove":true});
        b.actor_mut(j).put(pin);
    }
    advance(&mut b, 20.);
    let hits = tagged(&b);
    assert!(!hits.is_empty());
    assert!(hits.iter().all(|&(j, _)| j == hits[0].0), "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necrosis_uses_the_existing_gauge() {
    let mut b = shared_field("yanShip", "chess_char_1_14_a", None);
    let j = wait_enemies(&mut b, 1)[0];
    let mut gauge = crate::support::ordinary_damage(None, DamageType::Element, 1e6);
    gauge.element = Some("necrosis");
    b.deal_damage(j, gauge);
    assert!(b.fault().is_some_and(|f| f.contains("unsupported element gauge")));
    assert!(!b.actors()[j].flag(Flag::BurstLock));
}
