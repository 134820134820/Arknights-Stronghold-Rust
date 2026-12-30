use crate::operator_field::{advance, cast, close, scenario};
use crate::support;
use crate::trait_field::{build, record_tag, spec, tagged, unit};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle};
use simcore_model::combat::{DamageType, Status};
use simcore_model::unit_content::SkillKind;

#[derive(Debug, Default)]
struct Heals(Vec<(f64, usize)>);

fn join(spec: &mut Value, uid: u64, id: &str, row: i64, col: i64) {
    spec["players"][0]["units"].as_array_mut().unwrap().push(unit(uid, id, row, col, 0));
}

fn hurt(b: &mut Battle, i: usize, share: f64) {
    let hp = b.actors()[i].max_hp() * share;
    b.actor_mut(i).set_current_hp(hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn both_of_touchs_shots_heal_someone_beside_their_patient() {
    let mut b = scenario("char_613_acmedc", 2, 1, None, 20, |spec| {
        spec["players"][0]["units"][0]["col"] = json!(4);
        join(spec, 2, "chess_char_4_02_a", 9, 5);
        join(spec, 3, "chess_char_4_02_a", 10, 6);
    });
    let allies: Vec<_> = (0..b.actors().len()).filter(|&i| i != 0 && b.actors()[i].is_operator()).collect();
    cast(&mut b);
    b.content_mut().insert(Heals::default());
    b.hooks_mut().on_heal.observe_all(999, false, |b, source, target, _, opts| {
        if source == Some(0) && !opts.regen {
            let now = b.time();
            b.content_mut().get_or_default::<Heals>().0.push((now, target));
        }
    });
    for _ in 0..100 {
        for &i in &allies {
            hurt(&mut b, i, 0.3);
        }
        advance(&mut b, 1);
    }
    for &i in &allies {
        let at: Vec<_> = b.content().get::<Heals>().unwrap().0.iter().filter(|h| h.1 == i).map(|h| h.0).collect();
        assert!(at.len() >= 2 && at.len() % 2 == 0, "{i}: {at:?}");
        assert!(at.chunks(2).all(|pair| pair[0] == pair[1]), "{i}: {at:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn warfarins_gift_may_go_to_an_ally_whose_skill_is_on() {
    let mut b = scenario("chess_char_4_26_a", 1, 1, None, 20, |spec| {
        join(spec, 2, "chess_char_1_14_a", 10, 6);
        join(spec, 3, "chess_char_4_02_a", 10, 7);
        spec["spawns"][0]["count"] = json!(40);
        spec["spawns"][0]["interval"] = json!(0.);
    });
    advance(&mut b, 30);
    let gifts = |b: &Battle| b.content().get::<Gifts>().map_or(vec![], |g| g.0.clone());
    b.hooks_mut().on_sp_gain.on(-999, false, |b, i, _, source, _| {
        if source == simcore_engine::engine::SpSource::Talent {
            b.content_mut().get_or_default::<Gifts>().0.push(i);
        }
    });
    let on = b.actors().iter().position(|a| a.key().contains("chess_char_4_02")).unwrap();
    b.add_skill_charge(on);
    assert!(b.activate_ready_skill(on, simcore_engine::engine::SkillActivation::StoredCharge));
    let foes: Vec<_> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
    assert!(foes.len() >= 30, "{}", foes.len());
    for &j in &foes {
        assert!(b.actors()[on].active && b.actors()[on].skill_definition().unwrap().kind == SkillKind::Duration);
        for i in 0..3 {
            b.actor_mut(i).clear_skill_points();
        }
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1e9));
    }
    let kept = gifts(&b).iter().filter(|&&i| i != 0 && i != on).count() as f64 / foes.len() as f64;
    assert!((0.25..0.75).contains(&kept), "{kept}");
}
#[derive(Debug, Default)]
struct Gifts(Vec<usize>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn warfarins_module_scales_the_heals_she_gives_herself() {
    let mut b = scenario("chess_char_4_26_b", 1, 1, Some("uniequip_002_bldsk"), 20, |_| {});
    for (share, scale) in [(0.4, 1.15), (0.8, 1.)] {
        hurt(&mut b, 0, share);
        let hp = b.actors()[0].hp();
        b.heal(0, 0, 100., false);
        close(b.actors()[0].hp() - hp, 100. * scale);
    }
}

/// Yan's strategy of the summon with `count` members, and slimes standing where `foes` says.
fn yan(count: usize, foes: &[(i32, i32, f64)]) -> Battle {
    let mut s = spec(
        json!([unit(1, "chess_char_1_14_a", 10, 3, 0)]),
        json!({"yanShip": {"active": true, "tier": 2, "count": count}}),
    );
    s["players"][0]["bondEffectOverrides"]["bondeffect_yan_2"] = json!("bondeffect_yan");
    s["routes"] = foes.iter().map(|f| json!({"motion":"WALK","start":[f.0, f.1],"end":[9, 2],"checkpoints":[]})).collect();
    s["spawns"] = (0..foes.len())
        .map(|k| json!({"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"interval":0.1,"routeIndex":k}))
        .collect();
    s["enemyOverrides"]["enemy_1007_slime"]["stats"]["moveSpeed"] = json!(0.0001);
    s["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(1e7);
    let mut b = build(support::pack(), &s);
    while b.actors().iter().filter(|a| a.is_enemy()).count() < foes.len() {
        advance(&mut b, 1);
    }
    for (k, f) in foes.iter().enumerate() {
        let j = foe(&b, k);
        b.reposition_enemy(j, (f64::from(f.1), f64::from(f.0)));
        hurt(&mut b, j, f.2);
    }
    record_tag(&mut b, "flame");
    b
}

fn foe(b: &Battle, k: usize) -> usize {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).nth(k).unwrap()
}

fn dragons(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&i| b.actors()[i].key() == "enemy_9012_acloon").collect()
}

fn until(b: &mut Battle, seconds: f64, done: impl Fn(&Battle) -> bool) {
    for _ in 0..(seconds * 30.) as usize {
        if done(b) {
            return;
        }
        advance(b, 1);
    }
    panic!("not within {seconds} s");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_appears_where_the_level_sends_her_from() {
    let mut b = yan(9, &[(11, 7, 1.)]);
    assert_eq!(dragons(&b).len(), 1);
    assert_eq!(b.actors()[dragons(&b)[0]].position(), (7., 11.));
    until(&mut b, 10., |b| dragons(b).len() == 2);
    assert!((b.time() - 0.5).abs() < 0.07, "{}", b.time());
    let (x, y) = b.actors()[dragons(&b)[1]].position();
    assert!((x - 7.).abs() < 0.05 && (y - 11.).abs() < 0.05, "{x} {y}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_stops_where_her_attack_reaches() {
    let mut b = yan(6, &[(11, 3, 1.)]);
    advance(&mut b, 30 * 10);
    let i = dragons(&b)[0];
    let (x, y) = b.actors()[i].position();
    assert_eq!(y, 11.);
    assert!((4.8..5.3).contains(&x), "{x}");
    advance(&mut b, 60);
    assert_eq!(b.actors()[i].position(), (x, y));
    assert!(b.actors()[foe(&b, 0)].overlaps_circle(x, y, 2.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_burns_the_healthiest_enemy_near_her_from_one_second_on() {
    let mut b = yan(6, &[(11, 7, 0.3), (10, 7, 0.9), (9, 7, 1.)]);
    until(&mut b, 30., |b| dragons(b).first().is_some_and(|&i| b.actors()[i].active));
    let opened = b.time();
    until(&mut b, 3., |b| !tagged(b).is_empty());
    assert!((b.time() - opened - 1.).abs() < 0.07, "{}", b.time() - opened);
    let burnt = |b: &Battle| (0..3).map(|k| b.actors()[foe(b, k)].buffs().iter().any(|f| f.key == "acloon_s_2")).collect::<Vec<_>>();
    assert_eq!(burnt(&b), [false, true, false]);
    advance(&mut b, 30 * 5);
    let times: Vec<_> = tagged(&b).iter().filter(|h| h.0 == foe(&b, 1)).map(|h| h.1).collect();
    assert_eq!(times.len(), 6, "{times:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_keeps_her_channel_until_an_enemy_is_near() {
    let mut b = yan(6, &[(11, 5, 1.)]);
    advance(&mut b, 30 * 20);
    let i = dragons(&b)[0];
    assert!(!b.actors()[i].active);
    let (x, y) = b.actors()[i].position();
    let j = foe(&b, 0);
    b.reposition_enemy(j, (x, y));
    advance(&mut b, 60);
    assert!(b.actors()[i].active);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_yanyou_set_one_fire_on_one_enemy() {
    let mut b = yan(9, &[(11, 7, 1.)]);
    until(&mut b, 30., |b| dragons(b).len() == 2 && dragons(b).iter().all(|&i| b.actors()[i].active));
    let before = tagged(&b).len();
    advance(&mut b, 30 * 10);
    assert!((9..=11).contains(&(tagged(&b).len() - before)), "{}", tagged(&b).len() - before);
    // the first link ends and the other one takes over
    let first = dragons(&b)[0];
    b.end_skill(first);
    let before = tagged(&b).len();
    advance(&mut b, 30 * 5);
    assert!((4..=5).contains(&(tagged(&b).len() - before)), "{}", tagged(&b).len() - before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_short_stun_puts_out_yanyous_fire() {
    let mut b = yan(6, &[(11, 7, 1.)]);
    until(&mut b, 30., |b| !tagged(b).is_empty());
    let i = dragons(&b)[0];
    b.status(foe(&b, 0), i, Status::Stun, 0.5);
    let before = tagged(&b).len();
    advance(&mut b, 30 * 5);
    assert!(!b.actors()[i].active);
    assert_eq!(tagged(&b).len(), before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yanyou_crosses_the_burst_threshold_on_output() {
    use simcore_engine::engine::Buff;
    let mut b = yan(6, &[(11, 7, 1.)]);
    let (i, j) = (dragons(&b)[0], foe(&b, 0));
    let mut fill = crate::support::ordinary_damage(None, DamageType::Element, 999.);
    fill.element = Some("burn");
    b.deal_damage(j, fill);
    assert!(b.actors()[j].element_gauge("burn") >= 999.);
    let mut shield = Buff::new("test:guard", Value::Null);
    shield.set_absorption(1e6);
    b.actor_mut(j).put(shield);
    #[derive(Debug)]
    struct Seen;
    b.hooks_mut().on_damage_landing.from_unit(i, 0, false, |b, _, j, _, _| {
        assert!(b.actors()[j].in_burn_burst(), "output precedes take damage");
        b.content_mut().insert(Seen);
    });
    assert_eq!(b.deal_damage(j, crate::support::ordinary_damage(Some(i), DamageType::Arts, 20.)), 0.);
    assert!(b.content().get::<Seen>().is_some());
}
