use crate::equipment_field::{enemy, setup, start};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Buff, SkillActivation};
use simcore_model::combat::DamageType;

/// 绝技 with that many elites on the board.
fn elites(spec: &mut Value, count: usize) {
    let player = &mut spec["players"][0];
    for i in 1..count {
        player["units"].as_array_mut().unwrap().push(json!({
            "uid":i + 1,"kind":"chess","chessId":"chess_char_1_04_b","row":12,"col":i + 5,"dir":"LEFT",
            "items":[],"skillIndex":0,"potential":6
        }));
    }
    player["bonds"] = json!({"suntShip":{
        "active":true,"tier":if count >= 5 { 2 } else { 1 },"count":count,"layers":0
    }});
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn watch_respects_the_current_cost_threshold_with_five_elites() {
    let cost = |id, items: &[&str], sunt| {
        let mut spec = setup(id, items);
        if sunt {
            elites(&mut spec, 5);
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
        let mut hit = crate::support::ordinary_damage(Some(enemy(&b)), kind, 500.);
        hit.no_sp = condition == "ignoreSp";
        hit.cancel = condition == "cancelled";
        let sp = b.actors()[0].skill_points();
        assert_eq!(sp, 4.);
        b.hooks_mut().on_dodge.on(0, false, |b, target, _| {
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
        elites(&mut spec, 5);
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

    // The season gives each skill its own trigger. With the single rule on the chess record,
    // only S2 casts on taking damage.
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
            let hit = crate::support::ordinary_damage(Some(enemy(&b)), DamageType::Phys, 500.);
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
        elites(&mut spec, if tier == 2 { 5 } else { 4 });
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
        assert_eq!(carry, 5.);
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

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn natural_sp_banks_seconds_not_fractional_points() {
    use crate::spell_field::{field, step};
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let mut b = field("chess_char_4_07_a", 2);
    let start = b.actors()[0].skill_points();
    step(&mut b, 8);
    assert_eq!(b.actors()[0].skill_points(), start);
    b.gain_skill_points(0, 0.5, SpSource::Init, SpGainOptions::IGNORE_LOCK);
    b.actor_mut(0)
        .put(Buff::new("test:sp-rate", json!({"spRecoveryFinal":1.})));
    step(&mut b, 1);
    assert_eq!(b.actors()[0].skill_points(), start + 1.5);
    step(&mut b, 13);
    assert_eq!(b.actors()[0].skill_points(), start + 1.5);
    step(&mut b, 1);
    assert_eq!(b.actors()[0].skill_points(), start + 2.5);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_late_sp_listener_preserves_the_recovery_schedule() {
    use crate::spell_field::{field, step};
    use simcore_engine::engine::SpSource;
    #[derive(Debug, Default)]
    struct Gains(Vec<u32>);
    let mut b = field("chess_char_4_07_a", 2);
    let mut plain = field("chess_char_4_07_a", 2);
    b.audit(false);
    plain.audit(false);
    step(&mut b, 8);
    step(&mut plain, 8);
    b.hooks_mut().on_sp_gain.on(0, false, |b, i, _, source, _| {
        if i == 0 && source == SpSource::Time {
            let tick = b.tick;
            b.content_mut().get_or_default::<Gains>().0.push(tick);
        }
    });
    let mut expected = vec![];
    for _ in 0..65 {
        let before = plain.actors()[0].skill_points();
        let tick = plain.tick;
        step(&mut plain, 1);
        step(&mut b, 1);
        let after = plain.actors()[0].skill_points();
        if after > before {
            expected.push(tick);
        }
        assert_eq!(b.actors()[0].skill_points(), after);
    }
    assert!(expected.len() >= 2);
    assert_eq!(b.content().get::<Gains>().unwrap().0, expected);
}
