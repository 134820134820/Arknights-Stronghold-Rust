use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{
    Attr, Battle, Buff, DeathReason, RedeployCost, SkillActivation, StatusEvent,
};
use simcore_model::combat::{DamageType, Status};

fn spec(id: &str, bonds: &[(&str, i32, bool)]) -> Value {
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": id, "row": 10,
        "col": 3, "dir": "RIGHT", "items": []
    }]);
    spec["players"][0]["bonds"] = Value::Object(bonds.iter().map(|&(id, layers, active)| {
        (id.into(), json!({"active": active, "tier": i32::from(active), "count": 3, "layers": layers}))
    }).collect());
    spec["routes"][0]["start"] = json!([10, 4]);
    spec["spawns"] = json!([{
        "time": 1, "enemyKey": "enemy_1007_slime", "count": 35, "interval": 0, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 50000, "def": 500, "res": 0, "moveSpeed": 0.1
    }}});
    spec.clone()
}

fn build(pack: &Pack, spec: &Value, change_effects: impl FnOnce(&mut Value)) -> Battle {
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    change_effects(&mut data["effect"]);
    let mut battle = support::build(spec, &data).unwrap();
    support::step(&mut battle).unwrap();
    battle
}

fn advance(battle: &mut Battle, seconds: f64) {
    while battle.time() < seconds {
        support::step(battle).unwrap();
    }
}

fn enemies(battle: &Battle) -> Vec<usize> {
    battle
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(index, actor)| actor.is_enemy().then_some(index))
        .collect()
}

fn layers(battle: &Battle, bond: &str) -> f64 {
    battle.field_effects(0).layer_gains()[bond]
        .as_f64()
        .unwrap_or(0.)
}

/// Casts the unit's skill and runs to its spell, past the wind-up.
fn cast(battle: &mut Battle, unit: usize) {
    battle.stop_skill(unit);
    battle.add_skill_charge(unit);
    assert!(
        battle.activate_ready_skill(unit, SkillActivation::StoredCharge),
        "unit {unit} could not cast at {}",
        battle.time()
    );
    let start = battle.time();
    while battle.actors()[unit].spell_pending() {
        assert!(
            battle.time() < start + 3.,
            "unit {unit}: the cast at {start} never reached its spell"
        );
        support::step(battle).unwrap();
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_jack_and_aurora_resolve_damage_and_cold() {
    let pack = support::pack();
    for (form, mul, duration) in [("a", 1.25, 4.), ("b", 1.5, 8.)] {
        let jack = format!("chess_char_1_12_{form}");
        let jack_spec = spec(&jack, &[]);
        let mut battle = build(pack, &jack_spec, |_| {});
        let plain = build(pack, &jack_spec, |effect| {
            effect["units"][&jack]["traits"] = json!([])
        });
        assert_eq!(
            battle.actors()[0].attack(),
            plain.actors()[0].attack() * mul
        );
        assert_eq!(
            battle.actors()[0].max_hp(),
            plain.actors()[0].max_hp() * mul
        );
        advance(&mut battle, 1.1);
        let target = enemies(&battle)[0];
        assert_eq!(battle.actors()[target].defense(), 500.);
        let hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 700.);
        assert_eq!(battle.deal_damage(target, hit), 700.);

        let mut battle = build(pack, &spec(&format!("chess_char_3_07_{form}"), &[]), |_| {});
        advance(&mut battle, 1.1);
        let targets = enemies(&battle);
        let cold = |battle: &Battle, target: usize| {
            battle.actors()[target]
                .buffs()
                .iter()
                .find(|buff| buff.status_key() == "cold")
                .map(|buff| buff.left)
        };
        for &target in &targets[..2] {
            assert_eq!(cold(&battle, target), None);
            let hit = crate::support::ordinary_damage(Some(0), DamageType::True, 100.);
            assert_eq!(battle.deal_damage(target, hit), 100.);
            assert_eq!(cold(&battle, target), Some(duration));
        }
        advance(&mut battle, 1.2);
        let remaining = cold(&battle, targets[0]).unwrap();
        assert!(remaining < duration);
        battle.deal_damage(
            targets[0],
            crate::support::ordinary_damage(Some(0), DamageType::True, 100.),
        );
        assert_eq!(cold(&battle, targets[0]), Some(remaining));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_bond_traits_settle_attack_in_both_forms() {
    let pack = support::pack();
    for (form, points) in [
        ("a", [0.03, 0.03, 0.01, 0.01]),
        ("b", [0.07, 0.06, 0.02, 0.02]),
    ] {
        for (piece, bonds, atk) in [
            ("5_03", &[("iberiaShip", 7, false)][..], points[0]),
            (
                "5_13",
                &[("siracusaShip", 4, true), ("raidShip", 3, true)],
                points[1],
            ),
            (
                "2_10",
                &[("victoriaShip", 4, true), ("kjeragShip", 3, true)],
                points[2],
            ),
            (
                "6_18",
                &[("preciShip", 4, true), ("swiftShip", 3, false)],
                points[3],
            ),
        ] {
            let id = format!("chess_char_{piece}_{form}");
            let spec = spec(&id, bonds);
            let battle = build(pack, &spec, |_| {});
            let plain = build(pack, &spec, |effect| {
                effect["units"][&id]["traits"] = json!([])
            });
            let a = &battle.actors()[0];
            let p = &plain.actors()[0];
            assert!(
                (a.add(Attr::AtkPct) - p.add(Attr::AtkPct) - atk).abs() < 1e-12,
                "{id}"
            );
            assert!(a.attack() > p.attack(), "{id}");
            assert_eq!(
                a.add(Attr::SpRecoveryFlat),
                p.add(Attr::SpRecoveryFlat),
                "{id}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_skill_grants_settle_at_each_cast_and_stop_at_cap() {
    let pack = support::pack();
    for (form, scale) in [("a", 1.), ("b", 2.)] {
        for (piece, bonds, gain, cap) in [
            ("1_02", &["sargonShip"][..], 3., 3.),
            ("1_17", &["swiftShip", "skillfulShip"], 1., 2.),
            ("2_03", &["sargonShip", "steadShip"], 5., 5.),
            ("4_18", &["arcaneShip", "preciShip"], 4., 8.),
        ] {
            let id = format!("chess_char_{piece}_{form}");
            let bonds: Vec<_> = bonds.iter().map(|&key| (key, 0, true)).collect();
            let mut battle = build(pack, &spec(&id, &bonds), |_| {});
            for count in 1..=3 {
                cast(&mut battle, 0);
                for &(bond, _, _) in &bonds {
                    assert_eq!(
                        layers(&battle, bond),
                        (gain * f64::from(count)).min(cap) * scale,
                        "{id} {bond} cast {count}"
                    );
                }
                let later = battle.time() + 0.8;
                advance(&mut battle, later);
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_deploy_grants_settle_at_each_spawn_and_stop_at_cap() {
    let pack = support::pack();
    for (form, scale) in [("a", 1.), ("b", 2.)] {
        for (piece, bonds, gain, cap) in [
            ("4_08", &["sargonShip", "indomShip"][..], 6., 12.),
            ("6_13", &["raidShip", "indomShip"], 4., 16.),
            (
                "6_14",
                &["kazimierzShip", "kjeragShip", "lethaniaShip"],
                8.,
                24.,
            ),
        ] {
            let id = format!("chess_char_{piece}_{form}");
            let bonds: Vec<_> = bonds.iter().map(|&key| (key, 0, true)).collect();
            let mut battle = build(pack, &spec(&id, &bonds), |_| {});
            for count in 1..=5 {
                if count > 1 {
                    battle.retreat(0, DeathReason::Retreat, false, false);
                    assert!(
                        battle.redeploy_home(0, RedeployCost::Free),
                        "{id} deploy {count}"
                    );
                }
                for &(bond, _, _) in &bonds {
                    assert_eq!(
                        layers(&battle, bond),
                        (gain * f64::from(count)).min(cap) * scale,
                        "{id} {bond} deploy {count}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_kills_in_range_settle_at_each_threshold_and_stop_at_cap() {
    let pack = support::pack();
    for (form, scale) in [("a", 1.), ("b", 2.)] {
        for (piece, outcomes, every) in [
            ("1_19", &[("lethaniaShip", 2., 4.)][..], 1),
            ("4_01", &[("lethaniaShip", 1., 14.)], 1),
            ("5_25", &[("ursusShip", 1., 16.), ("swiftShip", 1., 8.)], 2),
        ] {
            let id = format!("chess_char_{piece}_{form}");
            let bonds: Vec<_> = outcomes.iter().map(|&(key, _, _)| (key, 0, true)).collect();
            let mut battle = build(pack, &spec(&id, &bonds), |_| {});
            // The 35 equal-offset spawns run on successive ticks starting at 30.
            advance(&mut battle, 65. / 30.);
            let victims = enemies(&battle);
            assert_eq!(victims.len(), 35, "{id}");
            for (count, victim) in victims.into_iter().enumerate() {
                assert!(battle.in_current_range(0, victim), "{id} victim {victim}");
                battle.knock_out(victim);
                for &(bond, gain, cap) in outcomes {
                    let expected = (gain * ((count + 1) / every) as f64).min(cap) * scale;
                    assert_eq!(
                        layers(&battle, bond),
                        expected,
                        "{id} {bond} kill {}",
                        count + 1
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_silverash_raises_own_and_front_layer_caps() {
    let pack = support::pack();
    for (form, cap, overlap) in [("a", 6., 8.), ("b", 8., 12.)] {
        let id = format!("chess_char_5_08_{form}");
        let mut spec = spec(&id, &[("sargonShip", 0, true)]);
        spec["spawns"][0]["time"] = json!(60);
        for (uid, col, chess) in [
            (2, 4, "chess_char_1_06_a"),
            (3, 2, &id),
            (4, 5, "chess_char_1_06_a"),
        ] {
            let mut unit = spec["players"][0]["units"][0].clone();
            unit["uid"] = json!(uid);
            unit["chessId"] = json!(chess);
            unit["col"] = json!(col);
            spec["players"][0]["units"]
                .as_array_mut()
                .unwrap()
                .push(unit);
        }
        let mut battle = build(pack, &spec, |effect| {
            // SilverAsh otherwise has no capped personal layer grant whose settlement can expose his cap.
            effect["units"][&id]["traits"]
                .as_array_mut()
                .unwrap()
                .push(json!("garrison_42_a"));
            effect["units"]["chess_char_1_06_a"]["traits"] = json!(["garrison_42_a"]);
        });
        for (unit, expected) in [overlap, cap, cap, 3.].into_iter().enumerate() {
            let before = layers(&battle, "sargonShip");
            for _ in 0..5 {
                cast(&mut battle, unit);
                let later = battle.time() + 0.8;
                advance(&mut battle, later);
            }
            assert_eq!(
                layers(&battle, "sargonShip") - before,
                expected,
                "{id} unit {unit}"
            );
        }
    }
}

fn status_left(battle: &Battle, unit: usize, key: &str) -> Option<f64> {
    battle.actors()[unit]
        .buffs()
        .iter()
        .find(|buff| buff.status_key() == key)
        .map(|buff| buff.left)
}

/// Steps to `until` and appends each freeze on `enemy` as (start, end).
fn record_freezes(battle: &mut Battle, enemy: usize, until: f64, runs: &mut Vec<(f64, f64)>) {
    while battle.time() < until {
        support::step(battle).unwrap();
        let frozen = status_left(battle, enemy, "freeze").is_some();
        match runs.last_mut() {
            Some(run) if run.1.is_infinite() && !frozen => run.1 = battle.time(),
            Some(run) if run.1.is_infinite() => {}
            _ if frozen => runs.push((battle.time(), f64::INFINITY)),
            _ => {}
        }
    }
}

// Two colds on an enemy pair up into a freeze: each brings a freeze that ends when that cold would have.
// So the freeze lasts until the later of the two colds expires and leaves no cold behind; a cold that
// lands during the freeze is kept and pairs with the next one. The Kjerag storm's cold is the same kind.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_kjerag_storm_and_gnosis_cold_freeze_until_the_later_cold_ends() {
    let pack = support::pack();
    let mut spec = spec("chess_char_4_09_b", &[("kjeragShip", 160, true)]);
    spec["players"][0]["bonds"]["kjeragShip"]["count"] = json!(6);
    spec["spawns"][0]["count"] = json!(1);
    let mut battle = build(pack, &spec, |_| {});
    let mut hold = Buff::new("test:hold", Value::Null);
    hold.persist = true;
    hold.flags = json!({"disarm": true, "noSp": true});
    battle.actor_mut(0).put(hold);
    advance(&mut battle, 1.1);
    let enemy = enemies(&battle)[0];
    assert!(battle.apply_status(None, enemy, StatusEvent::new(Status::Stun, 999.)));
    let cast_cold = |battle: &mut Battle| {
        cast(battle, 0);
        support::step(battle).unwrap();
    };

    // The first gust (25 s): 20 + 0.1 x 160 layers of cold, nothing to pair with yet.
    let mut runs = Vec::new();
    while status_left(&battle, enemy, "cold").is_none() {
        let next = battle.time() + 1. / 30.;
        record_freezes(&mut battle, enemy, next, &mut runs);
    }
    let gust = battle.time();
    let storm = status_left(&battle, enemy, "cold").unwrap();
    assert!((gust - 25.).abs() < 0.1, "first gust at {gust}");
    assert!((storm - 36.).abs() < 0.1, "storm cold {storm}");
    assert!(runs.is_empty());

    // Gnosis S2 five seconds later: frozen for the storm cold's remaining time; no cold left.
    record_freezes(&mut battle, enemy, gust + 5., &mut runs);
    cast_cold(&mut battle);
    let frozen = battle.time();
    let left = status_left(&battle, enemy, "freeze").unwrap();
    assert!(
        (left - (storm - (frozen - gust))).abs() < 0.1,
        "freeze {left}"
    );
    assert_eq!(status_left(&battle, enemy, "cold"), None);

    // Another S2 during the freeze stays a cold and does not lengthen the freeze.
    record_freezes(&mut battle, enemy, gust + 10., &mut runs);
    cast_cold(&mut battle);
    let cold = status_left(&battle, enemy, "cold").unwrap();
    assert!(cold > 2. && cold <= 3., "cold {cold}");
    let left = status_left(&battle, enemy, "freeze").unwrap();
    assert!(
        (left - (storm - (battle.time() - gust))).abs() < 0.1,
        "freeze {left}"
    );

    // The second gust (50 s) lands on the frozen enemy and stays as a full storm cold.
    record_freezes(&mut battle, enemy, gust + 25.1, &mut runs);
    let cold = status_left(&battle, enemy, "cold").unwrap();
    assert!((cold - storm).abs() < 0.2, "second gust cold {cold}");
    assert_eq!(runs.len(), 1);

    // The first freeze ends with the first storm cold (61 s); the second storm cold is left unpaired.
    record_freezes(&mut battle, enemy, gust + storm + 1., &mut runs);
    assert_eq!(runs.len(), 1);
    let (start, end) = runs[0];
    assert!(
        (start - frozen).abs() < 0.1 && (end - (gust + storm)).abs() < 0.1,
        "{runs:?}"
    );
    assert!(status_left(&battle, enemy, "cold").is_some());

    // The third gust (75 s) pairs with the second storm cold: storm on storm freezes for the new 36 s.
    record_freezes(&mut battle, enemy, gust + 50.1, &mut runs);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!((runs[1].0 - (gust + 50.)).abs() < 0.1, "{runs:?}");
    let left = status_left(&battle, enemy, "freeze").unwrap();
    assert!((left - storm).abs() < 0.2, "storm pair freeze {left}");
    assert_eq!(status_left(&battle, enemy, "cold"), None);
}

#[derive(Debug, Default)]
struct Casts {
    successes: usize,
    ends: Vec<bool>,
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn frncat_scratch_announces_only_a_successful_cast() {
    let pack = support::pack();
    for skill in [0, 1] {
        let mut spec = spec("chess_char_1_05_a", &[("sargonShip", 0, true)]);
        spec["players"][0]["units"][0]["items"] = json!(["chess_item_3_03_e_a"]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(skill);
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        data["unit"]["units"][0][0]["definition"]["bonds"] = json!(["sargonShip"]);
        let mut battle = support::build(&spec, &data).unwrap();
        battle.hooks_mut().on_skill_start.on(0, false, |b, _, _| {
            b.content_mut().get_or_default::<Casts>().successes += 1;
        });
        battle.hooks_mut().on_skill_end.on(0, false, |b, _, emits| {
            b.content_mut().get_or_default::<Casts>().ends.push(emits);
        });
        advance(&mut battle, 2.);
        battle.add_skill_charge(0);
        let until = battle.time() + 40.;
        let mut sargon = 0;
        while battle.time() < until {
            support::step(&mut battle).unwrap();
            let buffs = battle.actors()[0].buffs();
            sargon = sargon.max(buffs.iter().filter(|b| b.key.starts_with("bond:sargon")).count());
        }
        if skill == 1 {
            battle.stop_skill(0);
        }
        let casts = battle.content().get::<Casts>().unwrap();
        assert!(casts.successes > 0 && !casts.ends.is_empty(), "skill {skill}: {casts:?}");
        assert!(sargon > 0, "skill {skill}: no 萨尔贡 stack");
        let ordinary = skill == 1;
        assert!(casts.ends.iter().all(|&emits| emits == ordinary), "skill {skill}: {casts:?}");
        let blade = battle.actors()[0].buffs().iter().any(|b| b.key.ends_with(":stacks"));
        assert_eq!(blade, ordinary, "skill {skill}: 炎国短刀");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gnosis_second_skill_chills_before_it_hits() {
    let pack = support::pack();
    for (charged, cold_before, scale) in [(false, false, 1.27), (true, false, 1.54), (true, true, 1.54)] {
        let mut spec = spec("chess_char_4_09_b", &[]);
        spec["players"][0]["units"][0]["potential"] = json!(6);
        spec["spawns"][0]["count"] = json!(1);
        let mut battle = build(pack, &spec, |_| {});
        let mut hold = Buff::new("test:hold", Value::Null);
        hold.persist = true;
        hold.flags = json!({"disarm": true, "noSp": true});
        battle.actor_mut(0).put(hold);
        advance(&mut battle, 1.1);
        let enemy = enemies(&battle)[0];
        assert!(battle.apply_status(None, enemy, StatusEvent::new(Status::Stun, 999.)));
        if cold_before {
            assert!(battle.status(0, enemy, Status::Cold, 10.));
        }
        if charged {
            battle.add_skill_charge(0);
        }
        let before = battle.actors()[enemy].hp();
        cast(&mut battle, 0);
        support::step(&mut battle).unwrap();
        let hit = before - battle.actors()[enemy].hp();
        let base = battle.actors()[0].attack() * 1.6;
        assert!(
            (hit / base - scale).abs() < 1e-6,
            "charged={charged} cold_before={cold_before}: {}",
            hit / base
        );
        assert_eq!(status_left(&battle, enemy, "freeze").is_some(), charged);
        assert_eq!(status_left(&battle, enemy, "cold").is_some(), !charged);
    }
}
