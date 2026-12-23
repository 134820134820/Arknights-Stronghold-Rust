use crate::equipment_field::{enemy, setup, start};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Buff, DamageEvent, SkillActivation};
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn watch_respects_the_current_cost_threshold_with_five_elites() {
    let cost = |id, items: &[&str], sunt| {
        let mut spec = setup(id, items);
        if sunt {
            spec["players"][0]["bonds"] =
                json!({"suntShip":{"active":true,"tier":2,"count":5,"layers":0}});
        }
        start(&spec).actors()[0].current_sp_cost().unwrap()
    };
    let blue = "chess_char_2_02_b";
    let grey = "chess_char_1_07_b";
    assert_eq!(cost(blue, &[], true), 3.);
    assert_eq!(cost(grey, &[], true), 4.);
    for (item, discounted) in [("chess_item_4_11_e_a", 4.), ("chess_item_4_11_e_b", 3.)] {
        assert_eq!(cost(grey, &[item], false), discounted);
        assert_eq!(cost(blue, &[item], false), 3.);
        assert_eq!(cost(blue, &[item], true), 3.);
        assert_eq!(cost(grey, &[item], true), 3.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hurt_sp_precedes_target_dodge_but_not_early_rejection() {
    for (condition, expected, loss) in [
        ("plain", 1., true),
        ("shield", 1., false),
        ("invulnerable", 0., false),
        ("cancelled", 0., false),
        ("noSp", 0., true),
        ("ignoreSp", 0., true),
        ("dodgePhys", 1., false),
        ("dodgeArts", 1., false),
    ] {
        let mut b = start(&setup("chess_char_1_01_a", &[]));
        let mut buff = Buff::new(
            "test:incoming",
            if condition.starts_with("dodge") {
                json!({(condition):1.})
            } else {
                Value::Null
            },
        );
        buff.left = 2.;
        match condition {
            "shield" => buff.shield = 1,
            "invulnerable" | "noSp" => buff.flags = json!({(condition):true}),
            _ => {}
        }
        b.actor_mut(0).put(buff);
        let kind = if condition == "dodgeArts" {
            DamageType::Arts
        } else {
            DamageType::Phys
        };
        let mut hit = DamageEvent::new(Some(enemy(&b)), kind, 500.);
        hit.no_sp = condition == "ignoreSp";
        hit.cancel = condition == "cancelled";
        let sp = b.actors()[0].skill_points();
        assert_eq!(sp, 4.);
        b.hooks_mut().on_dodge.on(0, false, |b, target, _, _| {
            assert_eq!(b.actors()[target].skill_points(), 5.);
        });
        assert_eq!(b.deal_damage(0, hit) > 0., loss, "{condition}");
        assert_eq!(b.actors()[0].skill_points(), sp + expected, "{condition}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn watch_rounds_before_five_elites_on_deployed_chess() {
    for (id, skill, base, watch, both) in [
        ("2_15", 0, 6., 4., 3.),
        ("2_04", 0, 9., 7., 5.),
        ("4_06", 0, 11., 8., 6.),
        ("3_02", 0, 18., 14., 10.),
        ("3_07", 0, 22., 17., 12.),
        ("1_07", 1, 34., 27., 19.),
        ("2_07", 0, 8., 4., 3.),
    ] {
        let item = if base == 8. {
            "chess_item_4_11_e_b"
        } else {
            "chess_item_4_11_e_a"
        };
        let mut spec = setup(&format!("chess_char_{id}_b"), &[item]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(skill);
        let single = start(&spec);
        assert_eq!(single.actors()[0].base_sp_cost(), Some(base), "{id}");
        assert_eq!(single.actors()[0].current_sp_cost(), Some(watch), "{id}");
        spec["players"][0]["bonds"] =
            json!({"suntShip":{"active":true,"tier":2,"count":5,"layers":0}});
        assert_eq!(
            start(&spec).actors()[0].current_sp_cost(),
            Some(both),
            "{id}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blemishine_can_trigger_on_the_dodge_that_fills_her_bar() {
    use simcore_engine::engine::{SpGainOptions, SpSource};

    // The season data gives both skills their own auto-cast rule. With the chess data's single rule
    // instead, only S2 still casts on taking damage.
    for (index, official) in [(1, true), (2, true), (1, false)] {
        for (dodge, missing) in [(true, 1.), (true, 2.), (false, 1.)] {
            let mut spec = setup("chess_char_3_12_b", &[]);
            spec["players"][0]["units"][0]["skillIndex"] = json!(index);
            spec["routes"][0]["start"] = json!([10, 9]);
            let mut data = support::pack().resolve(&spec).unwrap();
            let trigger = &mut data["unit"]["units"][0][0]["definition"]["skill"]["trigger"];
            // Season resolution normally replaces chess.json's single TAKE_DAMAGE rule.
            assert_eq!(trigger["rule"], "OFFICIAL");
            if !official {
                *trigger = json!({"rule":"TAKE_DAMAGE"});
            }
            data["effect"] = support::pack().effects().clone();
            let mut b = support::build(&spec, &data).unwrap();
            // Let the initial operation cooldown expire outside melee range.
            for _ in 0..120 {
                support::step(&mut b).unwrap();
            }
            let actor = &b.actors()[0];
            if !official {
                assert_eq!(
                    actor.skill_definition().unwrap().rule,
                    simcore_model::combat::SkillTrigger::TakeDamage
                );
            }
            let gain = actor.current_sp_cost().unwrap() - missing - actor.skill_points();
            b.gain_skill_points(0, gain, SpSource::Init, SpGainOptions::IGNORE_LOCK);
            if dodge {
                b.actor_mut(0)
                    .put(Buff::new("test:dodge", json!({"dodgePhys":1.})));
            }
            assert!(!b.skill_ready(0));
            let hit = DamageEvent::new(Some(enemy(&b)), DamageType::Phys, 500.);
            assert_eq!(b.deal_damage(0, hit) == 0., dodge);
            assert_eq!(
                b.actors()[0].skill_casts(),
                u32::from(missing == 1.),
                "official {official}, skill {index}, dodge {dodge}, missing {missing}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sp_timing_sunt_keeps_prescheduled_points_through_the_first_cast() {
    for (tier, cost) in [(2, 28.), (1, 39.)] {
        let mut spec = setup("chess_char_3_03_b", &[]);
        spec["flags"]["leadIn"] = json!(3.8);
        spec["players"][0]["units"][0]["skillIndex"] = json!(1);
        spec["players"][0]["bonds"] =
            json!({"suntShip":{"active":true,"tier":tier,"count":5,"layers":0}});
        let mut b = start(&spec);
        assert_eq!(b.actors()[0].current_sp_cost(), Some(39.));
        for _ in 5..150 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.actors()[0].current_sp_cost(), Some(cost));
        if tier == 1 {
            assert!((b.actors()[0].skill_points() - 35.).abs() < 0.05);
            assert_eq!(b.actors()[0].charges(), 0);
            continue;
        }
        assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        let carry = b.actors()[0].skill_points();
        assert!((carry - 5.8).abs() < 0.05, "{carry}");
        for _ in 0..40 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.actors()[0].skill_points(), carry);
        for _ in 0..750 {
            support::step(&mut b).unwrap();
        }
        assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        assert_eq!(b.actors()[0].skill_points(), 0.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sp_timing_reprices_stored_charges_in_points() {
    use simcore_engine::engine::{SpGainOptions, SpSource};

    let mut spec = setup("chess_char_3_03_b", &[]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let mut data = support::pack().resolve(&spec).unwrap();
    data["unit"]["units"][0][0]["definition"]["skill"]["maxCharges"] = json!(2);
    data["effect"] = support::pack().effects().clone();
    for (total, charges, left) in [(50., 1, 22.), (56., 2, 0.), (65., 2, 9.)] {
        let mut b = support::build(&spec, &data).unwrap();
        support::step(&mut b).unwrap();
        let extra = total - b.actors()[0].skill_points();
        b.gain_skill_points(0, extra, SpSource::Bond, SpGainOptions::default());
        assert_eq!(b.actors()[0].charges(), 1);
        b.actor_mut(0).set_sp_cost(28.);
        assert_eq!(b.actors()[0].charges(), charges);
        assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        assert_eq!(b.actors()[0].charges(), charges - 1);
        assert!((b.actors()[0].skill_points() - left).abs() < 1e-6);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn excess_sp_survives_time_but_not_an_applied_positive_modifier() {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let mut spec = setup("chess_char_3_03_b", &[]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    for (source, amount, preserve) in [
        (SpSource::Time, 1., true),
        (SpSource::Bond, 0., true),
        (SpSource::Bond, 5., false),
        (SpSource::Attack, 1., false),
        (SpSource::Hurt, 1., false),
        (SpSource::Talent, 3., false),
    ] {
        let mut b = start(&spec);
        let initial = b.actors()[0].skill_points();
        assert!(initial > 28.);
        b.actor_mut(0).set_sp_cost(28.);
        assert_eq!(
            b.gain_skill_points(0, amount, source, SpGainOptions::default()),
            0.
        );
        assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        let expected = if preserve { initial - 28. } else { 0. };
        assert!(
            (b.actors()[0].skill_points() - expected).abs() < 1e-6,
            "{source:?}"
        );
    }
}
