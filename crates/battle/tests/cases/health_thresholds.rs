use crate::health_field::{held, setup, silent_to, step, with_mon3tr};
use crate::support;
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hp_toggles_follow_silent_damage_and_recovery() {
    for foe in [
        "enemy_1500_skulsr",
        "enemy_1050_lslime",
        "enemy_1509_mousek",
        "enemy_1025_reveng",
        "enemy_1539_reid",
    ] {
        let (mut b, e) = setup("chess_char_1_16_a", 0, None, foe);
        silent_to(&mut b, e, 0.51);
        step(&mut b, 2);
        assert!(!held(&b, e, "ab:lowhp"), "{foe}");
        silent_to(&mut b, e, 0.5);
        step(&mut b, 2);
        assert!(held(&b, e, "ab:lowhp"), "{foe} at half");
        let hp = b.actors()[e].max_hp();
        b.actor_mut(e).set_current_hp(hp * 0.6);
        step(&mut b, 2);
        assert!(!held(&b, e, "ab:lowhp"), "{foe} after recovery");
        silent_to(&mut b, e, 0.4);
        step(&mut b, 2);
        assert!(held(&b, e, "ab:lowhp"), "{foe} below half");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hp_fear_triggers_once_without_a_hit() {
    for foe in [
        "enemy_10083_hlbird",
        "enemy_10084_hlegle",
        "enemy_10085_hllevi_2",
    ] {
        let (mut b, e) = setup("chess_char_1_16_a", 0, None, foe);
        silent_to(&mut b, e, 0.51);
        step(&mut b, 2);
        assert!(!held(&b, e, "ab:fearRun"));
        silent_to(&mut b, e, 0.49);
        step(&mut b, 2);
        assert!(held(&b, e, "ab:fearRun"), "{foe}");
        step(&mut b, 155);
        assert!(!held(&b, e, "ab:fearRun"));
        b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1.));
        step(&mut b, 2);
        assert!(!held(&b, e, "ab:fearRun"));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hp_emergencies_do_not_need_a_hit() {
    for id in ["char_017_huang", "char_362_saga", "chess_char_5_16_a"] {
        let (mut b, _) = setup(id, 0, None, "enemy_1007_slime");
        silent_to(&mut b, 0, 0.8);
        step(&mut b, 2);
        assert!(!held(&b, 0, "talent:saga:qingming"));
        assert!(b.actors()[0].hp_ratio() < 0.81);
        silent_to(&mut b, 0, 0.10);
        step(&mut b, 2);
        let fired = if id == "char_362_saga" {
            held(&b, 0, "talent:saga:qingming")
        } else {
            b.actors()[0].hp_ratio() > 0.15
        };
        assert!(fired, "{id} {}", b.actors()[0].hp_ratio());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mon3tr_half_hp_blast_only_once_without_hits() {
    let (mut b, m, e) = with_mon3tr();
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |b, j, hit, _| {
            if j == e && hit.tags.contains(&"kalts:rattle") {
                *b.content_mut().get_or_default::<usize>() += 1;
            }
        });
    silent_to(&mut b, m, 0.55);
    step(&mut b, 2);
    assert_eq!(b.content().get::<usize>(), None);
    silent_to(&mut b, m, 0.48);
    step(&mut b, 2);
    assert_eq!(b.content().get::<usize>(), Some(&1));
    b.deal_damage(m, crate::support::ordinary_damage(None, DamageType::True, 1.));
    step(&mut b, 2);
    assert_eq!(b.content().get::<usize>(), Some(&1));
}

fn half_threshold(foe: &str, key: &str) {
    let (mut b, e) = setup("chess_char_1_16_a", 0, None, foe);
    if foe == "enemy_10081_mpplai" {
        for _ in 0..4 {
            b.deal_damage(e, crate::support::ordinary_damage(Some(0), DamageType::Phys, 10.));
        }
        step(&mut b, 100);
        assert!(held(&b, e, "ab:form"));
    }
    silent_to(&mut b, e, 0.51);
    step(&mut b, 2);
    assert!(!held(&b, e, key));
    silent_to(&mut b, e, 0.5);
    step(&mut b, 2);
    assert!(held(&b, e, key), "{foe}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_overloads_at_half() {
    half_threshold("enemy_2124_dyjsfg", "reg:overload");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_takes_the_level_s_two_blocks_then_three_after_overload() {
    use serde_json::Value;
    let season = support::season();
    let build = |overrides: &Value| {
        let mut spec = serde_json::from_str::<Value>(include_str!("../fixtures/crate.json"))
            .unwrap()["spec"]
            .take();
        spec["spawns"] =
            json!([{"time":0,"enemyKey":"enemy_2124_dyjsfg","count":1,"routeIndex":0}]);
        spec["enemyOverrides"] = overrides.clone();
        let mut data = season.pack.resolve(&spec).unwrap();
        data["effect"] = season.pack.effects().clone();
        let mut b = support::build(&spec, &data).unwrap();
        step(&mut b, 2);
        let e = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        (b, e)
    };
    let weight = |b: &Battle, e: usize| b.actors()[e].enemy_definition().unwrap().block_cnt;
    for level in ["act3autochess_h07_11", "act3autochess_h07_11_s"] {
        let (mut b, e) = build(&season.raw()["waves"][level]["overrides"]);
        assert_eq!(weight(&b, e), 2., "{level}");
        silent_to(&mut b, e, 0.5);
        step(&mut b, 2);
        assert_eq!(weight(&b, e), 3., "{level}");
        step(&mut b, 5);
        assert_eq!(weight(&b, e), 3., "{level}");
    }
    // Without the level's row the enemy's own volume stands.
    let (b, e) = build(&json!({}));
    assert_eq!(weight(&b, e), 3.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_enters_madness_at_half() {
    half_threshold("enemy_9033_acdeer", "boss:madness");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn translator_enrages_at_half() {
    half_threshold("enemy_10081_mpplai", "ab:anger");
}

fn mech(foe: &str) -> (Battle, usize) {
    let spec = json!({
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":267030,
        "kind":"hidden", "round":15, "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":100000,"poolHp":100000},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[]}],
        "spawns":[{"enemyKey":foe,"tag":"boss","routeIndex":0,"time":0.1,"count":1}],
        "routes":[{"motion":"WALK","start":[3,10],"end":[3,10],"steps":[{"t":"wait","s":999}]}]
    });
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 12);
    let e = b.actors().iter().position(|a| a.key() == foe).unwrap();
    (b, e)
}

fn plates(b: &Battle) -> usize {
    b.actors()
        .iter()
        .filter(|a| a.is_alive() && a.key() == "enemy_9027_acfnca")
        .count()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn armor_samples_half_health_inclusively() {
    let (mut b, e) = mech("enemy_9029_acfnc");
    silent_to(&mut b, e, 0.51);
    step(&mut b, 17);
    assert_eq!(plates(&b), 0);
    silent_to(&mut b, e, 0.5);
    step(&mut b, 17);
    assert_eq!(b.actors()[e].hp_ratio(), 0.5);
    // The call's cast of 2.5 s.
    assert_eq!(plates(&b), 0);
    step(&mut b, 75);
    assert_eq!(plates(&b), 2);
    step(&mut b, 17);
    assert_eq!(plates(&b), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn armor_waits_for_the_periodic_check() {
    let (mut b, e) = mech("enemy_9029_acfnc");
    // Spawn at 0.1 s, then cross between the 0.5 s and 1.0 s samples.
    step(&mut b, 12);
    silent_to(&mut b, e, 0.45);
    step(&mut b, 3);
    assert!((b.actors()[e].hp_ratio() - 0.45).abs() < 1e-6);
    assert_eq!(plates(&b), 0);
    step(&mut b, 12 + 75);
    assert_eq!(plates(&b), 2);
    let (hidden, _) = mech("enemy_9029_acfnc_2");
    assert_eq!(plates(&hidden), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn helm_guard_tracks_the_threshold_on_consecutive_ticks() {
    for foe in ["enemy_9013_acstmk", "enemy_9013_acstmk_2"] {
        let (mut b, e) = setup("chess_char_1_16_a", 0, None, foe);
        silent_to(&mut b, e, 0.19);
        step(&mut b, 1);
        assert!(held(&b, e, "boss:helmGuard"), "{foe} below threshold");
        let hp = b.actors()[e].max_hp();
        b.actor_mut(e).set_current_hp(hp * 0.2);
        step(&mut b, 1);
        assert!(!held(&b, e, "boss:helmGuard"), "{foe} at threshold");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_keeps_its_last_resistance_until_the_next_poll() {
    let (mut b, e) = setup("chess_char_1_16_a", 0, None, "enemy_2124_dyjsfg");
    let damage = |b: &mut Battle| {
        let before = b.actors()[e].hp();
        b.deal_damage(e, crate::support::ordinary_damage(Some(0), DamageType::Arts, 1000.));
        before - b.actors()[e].hp()
    };
    let moving = damage(&mut b);
    assert!((moving - 90.).abs() < 1e-6);
    let mut stun = simcore_engine::engine::Buff::new("test:stun", serde_json::Value::Null);
    stun.flags = json!({"stun": true});
    stun.persist = true;
    b.actor_mut(e).put(stun);
    assert_eq!(damage(&mut b), moving);
    step(&mut b, 3);
    assert!((damage(&mut b) - 585.).abs() < 1e-6);
    b.actor_mut(e).remove("test:stun");
    assert!((damage(&mut b) - 585.).abs() < 1e-6);
    step(&mut b, 3);
    assert_eq!(damage(&mut b), moving);
}
