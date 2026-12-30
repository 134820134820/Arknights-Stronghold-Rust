use crate::damage_field::{check, field, hit, loss, open_salt, overflow_shield, start, step, ursus};
use crate::support;
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

#[derive(Default, Debug)]
struct Taken(Vec<usize>);

fn watch_taken(b: &mut Battle) {
    b.content_mut().get_or_default::<Taken>();
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, _, _| {
        b.content_mut().get_or_default::<Taken>().0.push(j);
    });
}

fn taken_count(b: &Battle, target: usize) -> usize {
    b.content()
        .get::<Taken>()
        .unwrap()
        .0
        .iter()
        .filter(|&&j| j == target)
        .count()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_equipment_drain_preserves_one_hp_without_a_hit() {
    let (mut b, enemy) = ursus(6, &["chess_item_6_09_e_a"]);
    watch_taken(&mut b);
    b.actor_mut(0).put(overflow_shield(5.));
    b.actor_mut(0).set_current_hp(2.);
    step(&mut b, 31);
    check(b.actors()[0].hp(), 1.);
    // The overflow barrier blocks hits, and the drain is none.
    let barrier = |b: &Battle| {
        b.actors()[0].buffs().iter().find(|f| f.key == "varkis:barrier").map(|f| f.absorption())
    };
    assert_eq!(barrier(&b), Some(5.));
    assert_eq!(taken_count(&b, 0), 0);
    check(
        b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::True, 6.)),
        1.,
    );
    assert_eq!(barrier(&b), None);
    assert_eq!(taken_count(&b, 0), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_turdus_cost_does_not_react_as_damage() {
    let mut spec = field(&["3_03"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let (mut b, enemy) = start(&spec);
    watch_taken(&mut b);
    let hp = b.actors()[0].hp();
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
    check(b.actors()[0].hp(), hp * 0.85);
    assert_eq!(taken_count(&b, 0), 0);
    hit(&mut b, enemy, 0);
    assert_eq!(taken_count(&b, 0), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_rosesa_delay_reports_the_original_hit_once() {
    let mut spec = field(&["2_19", "1_16"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let (mut b, enemy) = start(&spec);
    open_salt(&mut b);
    watch_taken(&mut b);
    let amount = b.actors()[1].defense() + 100.;
    let direct = b.deal_damage(1, crate::support::ordinary_damage(Some(enemy), DamageType::Phys, amount));
    check(direct, 80.);
    assert_eq!(taken_count(&b, 1), 1);
    let taken = |b: &Battle| b.dump()["actors"][1]["stats"]["taken"].as_f64().unwrap();
    let at_hit = taken(&b);
    step(&mut b, 31);
    assert!(taken(&b) > at_hit);
    assert_eq!(taken_count(&b, 1), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_dseed_decay_does_not_emit_taken_events() {
    let mut spec = field(&["1_16"]);
    spec["spawns"][0]["enemyKey"] = json!("enemy_1367_dseed");
    let (mut b, t) = start(&spec);
    watch_taken(&mut b);
    assert!(loss(&mut b, t, 31) > 0.);
    assert_eq!(taken_count(&b, t), 0);
    hit(&mut b, 0, t);
    assert_eq!(taken_count(&b, t), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_lethania_decay_does_not_trigger_a_hit() {
    let mut spec = field(&["1_19"]);
    spec["players"][0]["bonds"] =
        json!({"lethaniaShip":{"active":true,"tier":2,"count":6,"layers":999}});
    spec["spawns"][0]["count"] = json!(12);
    spec["spawns"][0]["interval"] = json!(0.);
    let (mut b, first) = start(&spec);
    let n = b.actors().len();
    for t in first..n - 1 {
        b.lose_hp(t, 1e8, Some(0), &[]);
        if b.actors().len() > n {
            break;
        }
    }
    assert!(b.actors().len() > n);
    watch_taken(&mut b);
    assert!(loss(&mut b, n, 31) > 0.);
    assert_eq!(taken_count(&b, n), 0);
    hit(&mut b, n - 1, n);
    assert_eq!(taken_count(&b, n), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_egir_devour_kills_without_emitting_a_hit() {
    for devour in [false, true] {
        let mut spec = field(&["6_04", "1_16"]);
        spec["flags"]["leadIn"] = json!(3.9);
        spec["flags"]["startOpCooldown"] = json!(4.1);
        if devour {
            spec["players"][0]["bonds"] =
                json!({"egirShip":{"active":true,"tier":1,"count":3,"layers":0}});
        }
        let mut data = support::pack().resolve(&spec).unwrap();
        data["effect"] = support::pack().effects().clone();
        let mut b = support::build(&spec, &data).unwrap();
        watch_taken(&mut b);
        step(&mut b, 121);
        assert_eq!(b.actors()[1].alive, !devour);
        assert_eq!(taken_count(&b, 1), 0);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_gavial_repayment_is_not_another_hit() {
    let mut spec = field(&["6_diy1"]);
    spec["players"][0]["units"][0]["diy"] = json!({"charId":"char_1026_gvial2","skillIndex":2});
    spec["players"][0]["units"][0]["skillIndex"] = json!(2);
    let (mut b, e) = start(&spec);
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
    watch_taken(&mut b);
    let now = b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, 200.));
    assert!(now > 0. && now < 200.);
    assert_eq!(taken_count(&b, 0), 1);
    b.end_skill(0);
    assert!(b.actors()[0].buffs().iter().any(|f| f.key == "gvial:bleed"));
    assert!(loss(&mut b, 0, 7) > 0.);
    assert_eq!(taken_count(&b, 0), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_fear_cage_drains_without_hits() {
    let mut spec = field(&["1_16"]);
    spec["spawns"][0]["enemyKey"] = json!("enemy_1535_wlfmster");
    spec["enemyOverrides"] =
        json!({"enemy_1535_wlfmster":{"stats":{"maxHp":1e7,"moveSpeed":0.01,"atk":0}}});
    let (mut b, e) = start(&spec);
    for _ in 0..1950 {
        if b.actors()[0].buffs().iter().any(|f| f.key == "ab:fearCage") {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[0].buffs().iter().any(|f| f.key == "ab:fearCage"));
    watch_taken(&mut b);
    assert!(loss(&mut b, 0, 31) > 0.);
    assert_eq!(taken_count(&b, 0), 0);
    hit(&mut b, e, 0);
    assert_eq!(taken_count(&b, 0), 1);
}

// The 逐腐兽 bleed cannot kill: it stops at 1 HP, so alone it never takes an operator down, however long
// it lasts.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nhstlk_bleed_stops_at_one_hp() {
    for key in ["enemy_1270_nhstlk", "enemy_1270_nhstlk_2"] {
        // The 逐腐兽 walks into the blocking operator; a token attack only starts the bleed.
        let spec = json!({
            "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":1,
            "kind":"boss", "round":14, "boss":{"poolMax":996000,"poolHp":996000}, "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
            "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[{"uid":1,"kind":"chess",
                "chessId":"chess_char_1_16_a","row":3,"col":9,"dir":"RIGHT","items":[]}]}],
            "spawns":[{"enemyKey":key,"routeIndex":0,"time":0,"count":1}],
            "routes":[{"motion":"WALK","start":[3,10],"end":[3,8],"checkpoints":[]}],
            "enemyOverrides":{key:{"stats":{"atk":1}}}
        });
        let (mut b, _) = start(&spec);
        let enemy = b
            .actors()
            .iter()
            .position(|a| a.is_enemy() && a.key() == key)
            .unwrap();
        let bleeding = |b: &Battle| b.actors()[0].buffs().iter().any(|f| f.key == "ab:bleed");
        for _ in 0..600 {
            if bleeding(&b) {
                break;
            }
            step(&mut b, 1);
        }
        assert!(bleeding(&b), "{key} never started the bleed");
        assert!(b.status(enemy, enemy, simcore_model::combat::Status::Stun, 60.));
        b.actor_mut(0).set_current_hp(30.);
        step(&mut b, 120);
        assert!(b.actors()[0].is_alive(), "{key} bleed killed the operator");
        check(b.actors()[0].hp(), 1.);
        assert!(bleeding(&b));
    }
}

// The 1 HP floor applies only to the HP loss, after the shield has taken its share of the full tick,
// as for the equipment drain above.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nhstlk_bleed_spends_the_shield_before_stopping_at_one_hp() {
    let (mut b, _) = start(&field(&["1_16"]));
    b.actor_mut(0).put(overflow_shield(5.));
    b.actor_mut(0).set_current_hp(2.);
    b.actor_mut(0).apply_enemy_bleed(100., 10.);
    step(&mut b, 31);
    assert!(b.actors()[0].is_alive());
    check(b.actors()[0].hp(), 1.);
    assert!(
        !b.actors()[0]
            .buffs()
            .iter()
            .any(|f| f.key == "varkis:barrier")
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_turbine_glove_is_only_lost_with_hp() {
    let mut spec = field(&["1_08"]);
    spec["players"][0]["units"][0]["items"] = json!(["chess_item_2_10_e_a"]);
    let (mut b, enemy) = start(&spec);
    step(&mut b, 95);
    let gloved = |b: &Battle| b.actors()[0].buffs().iter().any(|buff| buff.key.ends_with(":glove"));
    assert!(gloved(&b));
    let mut gauge = crate::support::ordinary_damage(Some(enemy), DamageType::Element, 50.);
    gauge.element = Some("burn");
    b.deal_damage(0, gauge);
    assert!(gloved(&b));
    b.actor_mut(0).put(overflow_shield(1000.));
    let hp = b.actors()[0].hp();
    b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::True, 100.));
    assert_eq!(b.actors()[0].hp(), hp);
    assert!(gloved(&b));
    b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::True, 2000.));
    assert!(!gloved(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn overflow_barrier_decays_by_the_second_after_the_skill() {
    let mut spec = field(&["1_10"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let (mut b, _) = start(&spec);
    b.actor_mut(0).resume_skill_without_events();
    b.heal(0, 0, 1000., false);
    let left = |b: &Battle| {
        b.actors()[0].buffs().iter().find(|f| f.key == "varkis:barrier").map_or(0., |f| f.absorption())
    };
    let full = left(&b);
    b.end_skill(0);
    let mut drops = Vec::new();
    let mut last = full;
    for frame in 0..75 {
        step(&mut b, 1);
        if left(&b) != last {
            drops.push((frame, last - left(&b)));
            last = left(&b);
        }
    }
    assert!(matches!(drops.len(), 2 | 3), "{drops:?}");
    assert!((drops[1].0 - drops[0].0 - 30i32).abs() <= 1, "{drops:?}");
    assert!(drops.iter().all(|&(_, d)| d == drops[0].1 && d > 0.), "{drops:?}");
}
