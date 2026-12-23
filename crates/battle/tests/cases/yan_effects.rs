use crate::support;
use crate::trait_field::{advance, build, record_tag, spec, tagged, unit, wait_enemies};
use serde_json::{Value, json};
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::DamageType;

#[derive(Debug, Default)]
struct Elements(Vec<&'static str>);

// The 炎 power tier draws one of five elements; the fifth is rampage, never necrosis.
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
        b.deal_damage(es[0], DamageEvent::new(Some(0), DamageType::Phys, 1.));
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
