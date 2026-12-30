use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{
    Battle, Buff, Frame, SkillActivation, SpGainOptions, SpSource,
};
use simcore_model::combat::DamageType;

const DT: f64 = Frame::FIELD.seconds;

fn field() -> Value {
    crate::base_spec()
}

fn build(spec: &Value, pack: &simcore::pack::Pack) -> Battle {
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(spec, &data).unwrap()
}

fn caledo_field(pack: &simcore::pack::Pack, id: &str) -> Battle {
    let mut spec = field();
    spec["players"][0]["units"][0] = json!({
        "uid": 1, "kind": "chess", "chessId": id, "row": 9,
        "col": 6, "dir": "RIGHT", "items": [], "skillIndex": 1, "potential": 6
    });
    spec["routes"][0]["start"] = json!([9, 6]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1007_slime", "count": 6, "interval": 0.2, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 15000, "moveSpeed": 0.05
    }}});
    build(&spec, pack)
}

#[derive(Debug, Default)]
struct CheckedBlockCap(bool);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn caledo_s2_prefers_blocked_enemies_and_limits_target_count_to_block() {
    let pack = support::pack();
    let mut b = caledo_field(pack, "chess_char_1_20_b");
    support::step(&mut b).unwrap();
    b.actor_mut(0).put(Buff::new(
        "test:moreTargets",
        json!({"maxTargets": 5, "blockCnt": -2}),
    ));
    b.gain_skill_points(0, 60., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    b.hooks_mut()
        .on_select_attack_targets
        .on(-100, false, |b, i, targets| {
            if !b.actors()[i].active || b.attack_candidates(i, None).len() < 2 {
                return;
            }
            assert_eq!(targets.len(), 1);
            assert_eq!(b.actors()[targets[0]].blocker(), Some(i));
            b.content_mut().get_or_default::<CheckedBlockCap>().0 = true;
        });
    for _ in 0..200 {
        support::step(&mut b).unwrap();
        if b.content().get::<CheckedBlockCap>().is_some_and(|p| p.0) {
            return;
        }
    }
    panic!("expected one blocked target and additional candidates during Caleido S2");
}

fn element_hit(b: &mut Battle, target: usize, element: &'static str, amount: f64) {
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Element, amount);
    hit.element = Some(element);
    b.deal_damage(target, hit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn caledo_module_scales_elemental_output_from_other_effects_only_while_blocking() {
    let pack = support::pack();
    for (id, expected) in [("chess_char_1_20_a", 100.), ("chess_char_1_20_b", 115.)] {
        let mut b = caledo_field(pack, id);
        support::step(&mut b).unwrap();
        assert!(!b.actors()[0].is_blocking());
        element_hit(&mut b, 0, "erosion", 100.);
        assert_eq!(b.actors()[0].element_gauge("erosion"), 100.);

        for _ in 0..60 {
            if b.actors()[0].is_blocking() {
                break;
            }
            support::step(&mut b).unwrap();
        }
        let target = b.actors()[0].blocked_enemies()[0];
        element_hit(&mut b, target, "neural", 100.);
        element_hit(&mut b, 0, "burn", 100.);
        for (i, element) in [(target, "neural"), (0, "burn")] {
            assert!((b.actors()[i].element_gauge(element) - expected).abs() < 1e-9);
        }
    }
}

fn caledo_regen(b: &Battle) -> Option<f64> {
    b.actors()[0]
        .buffs()
        .iter()
        .find(|buff| buff.key == "caledo:regen")
        .and_then(|buff| buff.mods()["hpRegenRatio"].as_f64())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn caledo_regeneration_starts_with_burst_and_ends_on_lock_expiry() {
    let pack = support::pack();
    let mut b = caledo_field(pack, "chess_char_1_20_b");
    support::step(&mut b).unwrap();
    for (element, burst_key, expected) in [
        ("rampage", "rampageBurst", 0.08),
        ("burn", "burnBurst", 0.02),
    ] {
        element_hit(&mut b, 0, element, 1000.);
        assert_eq!(caledo_regen(&b), Some(expected));
        support::step(&mut b).unwrap();
        let mut lock = b.actors()[0]
            .buffs()
            .iter()
            .find(|buff| buff.key == burst_key)
            .unwrap()
            .clone();
        lock.left = DT;
        b.actor_mut(0).put(lock);
        b.hooks_mut().on_tick.on(100, true, |b, _| {
            assert_eq!(caledo_regen(b), None);
        });
        support::step(&mut b).unwrap();
        assert_eq!(caledo_regen(&b), None);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jieyun_s1_chakram_hits_the_airborne_enemy_within_its_impact_radius() {
    let pack = support::pack();
    let mut spec = field();
    spec["players"][0]["units"][0] = json!({
        "uid": 1, "kind": "chess", "chessId": "chess_char_2_24_b", "row": 10,
        "col": 7, "dir": "RIGHT", "items": [], "skillIndex": 0, "potential": 6
    });
    spec["spawns"] = json!([
        {"time": 0, "enemyKey": "enemy_1007_slime", "count": 3, "interval": 0.01, "routeIndex": 0},
        {"time": 0, "enemyKey": "enemy_1005_yokai", "count": 1, "interval": 0.01, "routeIndex": 0}
    ]);
    spec["enemyOverrides"] = json!({
        "enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 15000, "moveSpeed": 0.01}},
        "enemy_1005_yokai": {"stats": {"atk": 0, "maxHp": 15000, "moveSpeed": 0.01}},
    });
    let mut b = build(&spec, pack);
    // Four spawns plus two positive sub-frame gaps, each costing one tick.
    for _ in 0..6 {
        support::step(&mut b).unwrap()
    }
    let ground: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| (a.key() == "enemy_1007_slime").then_some(i))
        .collect();
    let air = b
        .actors()
        .iter()
        .position(|a| a.key() == "enemy_1005_yokai")
        .unwrap();
    assert!(b.actors()[air].is_flying());
    let [main, edge, far]: [usize; 3] = ground.try_into().unwrap();
    // a 1.0-tile circle against the 0.1-tile ground body.
    let targets = [main, air, edge, far];
    for (i, position) in targets
        .into_iter()
        .zip([(9., 10.), (9., 10.5), (9., 11.05), (9., 11.15)])
    {
        b.actor_mut(i).set_position(position);
    }
    b.gain_skill_points(0, 30., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..20 {
        if b.actors()[0].active {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[0].active);
    let before = targets.map(|i| b.actors()[i].hp());
    assert!(b.force_attack(0, Some(&[main]), false));
    b.actor_mut(0).set_no_attack(true);
    assert_eq!(targets.map(|i| b.actors()[i].hp()), before);
    for _ in 0..25 {
        support::step(&mut b).unwrap()
    }
    let after = targets.map(|i| b.actors()[i].hp());
    assert!(after[0] < before[0]);
    assert!(after[1] < before[1]);
    assert!(after[2] < before[2]);
    assert_eq!(after[3], before[3]);
    for _ in 0..25 {
        support::step(&mut b).unwrap()
    }
    assert_eq!(targets.map(|i| b.actors()[i].hp()), after);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swire_s1_expands_the_guide_without_buffing_the_holder_or_expanding_attacks() {
    let pack = support::pack();
    let mut spec = field();
    let positions = [
        ("chess_char_3_27_b", 9, 7, 0),
        ("chess_char_1_01_a", 10, 6, 1),
        ("chess_char_1_10_a", 9, 5, 1),
        ("chess_char_1_20_b", 10, 5, 1),
        ("chess_char_2_24_a", 10, 7, 0),
    ];
    spec["players"][0]["units"] = Value::Array(
        positions
            .iter()
            .enumerate()
            .map(|(k, (id, row, col, skill))| {
                json!({"uid": k + 1, "kind": "chess", "chessId": id, "row": row, "col": col,
            "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6})
            })
            .collect(),
    );
    let mut b = build(&spec, pack);
    let actor = |b: &Battle, uid| {
        b.actors()
            .iter()
            .position(|a| a.uid() == &json!(uid))
            .unwrap()
    };
    let aura = |b: &Battle| {
        [1, 2, 3, 4, 5].map(|uid| {
            b.actors()[actor(b, uid)]
                .buffs()
                .iter()
                .find(|buff| buff.key == "talent:swire_guide")
                .and_then(|buff| buff.mods()["atkPct"].as_f64())
        })
    };
    support::step(&mut b).unwrap();
    assert_eq!(aura(&b), [None, Some(0.12), None, None, None]);
    let i = actor(&b, 1);
    let attack_range = b.actors()[i].range_keys().to_vec();
    b.gain_skill_points(i, 60., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    for _ in 0..20 {
        if b.actors()[i].active {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[i].active);
    assert_eq!(b.actors()[i].range_keys(), attack_range);
    assert_eq!(aura(&b), [None, Some(0.24), Some(0.24), Some(0.24), None]);
    let moved = actor(&b, 3);
    let pos = b.actors()[moved].position();
    b.actor_mut(moved).set_position((2., 9.));
    support::step(&mut b).unwrap();
    assert_eq!(aura(&b), [None, Some(0.24), None, Some(0.24), None]);
    b.actor_mut(moved).set_position(pos);
    b.end_skill(i);
    assert_eq!(aura(&b), [None, Some(0.12), None, None, None]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_deathrattles_count_for_leaks_without_growing_the_wave_total() {
    let pack = support::pack();
    for (parent, child, count, killed, kind) in [
        ("enemy_1222_dpvt", "enemy_1220_dzoms", 1, true, "normal"),
        ("enemy_1361_dthrow", "enemy_1220_dzoms", 1, true, "normal"),
        ("enemy_1362_dfat", "enemy_1221_dzomg", 1, true, "normal"),
        ("enemy_1133_harchn_2", "enemy_1138_tumor", 4, true, "normal"),
        ("enemy_1133_harchn_2", "enemy_1138_tumor", 4, true, "unite"),
        (
            "enemy_1133_harchn_2",
            "enemy_1138_tumor",
            1,
            false,
            "normal",
        ),
    ] {
        let mut spec = field();
        spec["kind"] = json!(kind);
        spec["players"][0]["units"] = json!([]);
        spec["routes"][0] =
            json!({"motion":"WALK", "start":[9, 7], "end":[9, 2], "checkpoints":[]});
        spec["spawns"] =
            json!([{"time":0, "enemyKey":parent, "routeIndex":0, "sourcePlayerId":"ai_0"}]);
        let mut b = build(&spec, pack);
        support::step(&mut b).unwrap();
        let index = b.actors().iter().position(|a| a.key() == parent).unwrap();
        if killed {
            b.kill_wave_actor(index, None);
        }
        for _ in 0..720 {
            support::step(&mut b).unwrap();
            if b.result.is_some() {
                break;
            }
            if !killed && b.actors().iter().any(|a| a.key() == child) {
                b.force_end("timeout");
                break;
            }
        }
        let result = b
            .result
            .as_ref()
            .unwrap_or_else(|| panic!("{parent} {kind} did not finish"));
        if killed {
            assert_eq!(result["reason"], "cleared", "{parent} {kind}");
        }
        let row = &result["perPlayer"]["ai_0"];
        let leaks = row["leaked"].as_array().unwrap();
        let children: Vec<_> = leaks
            .iter()
            .filter(|leak| leak["enemyKey"] == child)
            .collect();
        assert_eq!(children.len(), count, "{parent} {kind}");
        assert_eq!(row["total"], 1, "{parent} {kind}");
        assert_eq!(row["resolved"], 1, "{parent} {kind}");
        for leak in children {
            assert_eq!(leak["lpr"].as_f64(), Some(1.));
            // Periodically summoned children count too: only a harmless summon, or one that costs less than 1 life
            // point, does not.
            assert_eq!(leak["counted"], true);
            assert_eq!(leak["sourcePlayerId"], "ai_0");
            assert_eq!(
                leak["uniteRuntime"].as_bool().unwrap_or(false),
                kind == "unite"
            );
        }
        if killed {
            assert_eq!(row["perfect"], false);
            assert_eq!(row["leaked"].as_array().unwrap().len(), count);
        }
    }
}

/// Runs `spawns` (enemy key, route start column) along row 9 toward column 2 with no operators, lets `setup` act
/// on the first tick, and returns the leaks of `children` from the finished battle's ai_0 row.
fn walking_child_leaks(
    pack: &simcore::pack::Pack,
    spawns: &[(&str, i64)],
    children: &[&str],
    setup: fn(&mut Battle),
) -> (Value, Vec<Value>) {
    let mut spec = field();
    spec["players"][0]["units"] = json!([]);
    spec["routes"] = spawns
        .iter()
        .map(|&(_, col)| json!({"motion":"WALK", "start":[9, col], "end":[9, 2], "checkpoints":[]}))
        .collect();
    spec["spawns"] = spawns
        .iter()
        .enumerate()
        .map(|(i, &(key, _))| json!({"time":0, "enemyKey":key, "routeIndex":i, "sourcePlayerId":"ai_0"}))
        .collect();
    let mut b = build(&spec, pack);
    for _ in spawns {
        support::step(&mut b).unwrap();
    }
    setup(&mut b);
    for _ in 0..3600 {
        support::step(&mut b).unwrap();
        if b.result.is_some() {
            break;
        }
    }
    let row = b.result.as_ref().expect("the battle did not finish")["perPlayer"]["ai_0"].clone();
    let leaks = row["leaked"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|leak| children.iter().any(|&key| leak["enemyKey"] == key))
        .cloned()
        .collect();
    (row, leaks)
}

fn index_of(b: &Battle, key: &str) -> usize {
    b.actors()
        .iter()
        .position(|a| a.key() == key && a.is_alive())
        .unwrap()
}

// A summoned enemy reaching the exit is a leak unless it is harmless or costs less than 1 life point. The
// breeder's death spawn, the 集养者 split and the parasite's 大君之赐 (1 life point each) all leak, counted,
// outside the scheduled total.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_walking_summons_count_for_leaks() {
    let pack = support::pack();
    let brood = [
        "enemy_1434_dsshel",
        "enemy_1436_dsdivi",
        "enemy_1433_dsbasi",
    ];
    let (row, leaks) = walking_child_leaks(pack, &[("enemy_1437_dsfull", 7)], &brood, |b| {
        let i = index_of(b, "enemy_1437_dsfull");
        b.kill_wave_actor(i, None);
    });
    assert!(!leaks.is_empty(), "{row}");
    assert_eq!(row["total"], 1);
    for leak in &leaks {
        assert_eq!(leak["counted"], true, "{leak}");
        assert_eq!(leak["isToken"], true, "{leak}");
    }

    // The split copy leaks with its parent: two counted leaks against one scheduled enemy.
    let (row, leaks) = walking_child_leaks(
        pack,
        &[("enemy_1436_dsdivi", 7)],
        &["enemy_1436_dsdivi"],
        |b| {
            let i = index_of(b, "enemy_1436_dsdivi");
            let hp = b.actors()[i].hp();
            b.deal_damage(i, crate::support::ordinary_damage(None, DamageType::True, hp * 0.6));
        },
    );
    assert_eq!(leaks.len(), 2, "{row}");
    assert_eq!(row["total"], 1);
    assert!(leaks.iter().all(|leak| leak["counted"] == true), "{row}");
    assert_eq!(leaks.iter().filter(|leak| leak["isToken"] == true).count(), 1, "{row}");

    let (row, leaks) = walking_child_leaks(
        pack,
        &[("enemy_9030_acpara", 7), ("enemy_1007_slime", 7)],
        &["enemy_1221_dzomg"],
        |b| {
            let i = index_of(b, "enemy_1007_slime");
            b.kill_wave_actor(i, None);
        },
    );
    assert_eq!(leaks.len(), 1, "{row}");
    assert_eq!(row["total"], 2);
    assert_eq!(leaks[0]["counted"], true);
    assert_eq!(leaks[0]["lpr"].as_f64(), Some(1.));
}

/// The tumor's blocker attacks at a fifth of its speed, once however many it blocks: the factor multiplies the attack
/// speed and goes with the block.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_blocked_tumor_leaves_a_fifth_of_the_attack_speed() {
    use crate::attack_field::{op, scenario, step};
    use crate::summon_field::enemies;
    let mut b = scenario(vec![op("chess_char_1_16_a", 0, 5)], "enemy_1138_tumor", 6, 2);
    let base = b.actors()[0].interval();
    b.actor_mut(0).put(Buff::new("test:fast", json!({"aspd":68.,"batPct":-0.5})));
    assert!((b.actors()[0].interval() - base * 0.5 / 1.68).abs() < 1e-9);
    let tumors = enemies(&b);
    for &j in &tumors {
        b.reposition_enemy(j, (5.2, 9.));
    }
    step(&mut b, 3);
    assert_eq!(b.actors()[0].blocked_enemies().len(), 2);
    let slowed = |b: &Battle| (b.actors()[0].interval() - base * 0.5 / 0.336).abs() < 1e-9;
    assert!(slowed(&b), "{} from {base}", b.actors()[0].interval());
    b.kill_wave_actor(tumors[0], None);
    step(&mut b, 1);
    assert!(slowed(&b));
    b.kill_wave_actor(tumors[1], None);
    assert!((b.actors()[0].interval() - base * 0.5 / 1.68).abs() < 1e-9);
}
