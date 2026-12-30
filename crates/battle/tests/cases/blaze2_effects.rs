//! 烛煌 (char_1040_blaze2): her ally burn, her burning ground and her fall.
use crate::operator_field::{advance, cast, enemy, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, Flag, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

const BLAZE: &str = "chess_char_6_02_a";

#[derive(Default, Debug)]
struct Burns(Vec<(u32, usize, f64)>);

/// Records her burn hits on enemies: tick, target, amount.
fn record(b: &mut Battle) {
    b.hooks_mut().on_damage_applied.on(0, false, |b, j, hit, amount, _| {
        if hit.tags.contains(&"blazeAid") || hit.tags.contains(&"blazeGround") {
            let tick = b.tick;
            b.content_mut().get_or_default::<Burns>().0.push((tick, j, amount));
        }
    });
}

fn burns(b: &Battle, j: usize) -> Vec<(u32, f64)> {
    b.content().get::<Burns>().map_or(Vec::new(), |h| h.0.iter().filter(|h| h.1 == j).map(|h| (h.0, h.2)).collect())
}

fn field(skill: usize, enemies: usize, extra: &[(i32, i32)]) -> Battle {
    let mut b = scenario(BLAZE, skill, enemies, None, 20, |spec| {
        let base = spec["players"][0]["units"][0].clone();
        for (k, &(row, col)) in extra.iter().enumerate() {
            let mut unit = base.clone();
            unit["uid"] = json!(k + 2);
            unit["row"] = json!(row);
            unit["col"] = json!(col);
            spec["players"][0]["units"].as_array_mut().unwrap().push(unit);
        }
    });
    record(&mut b);
    b
}

fn cast_unit(b: &mut Battle, i: usize) {
    b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
}

fn atk(b: &mut Battle, i: usize) {
    b.actor_mut(i).put(Buff::new("test:atk", json!({"atkFlat": 1000.})));
}

// Nothing can hurt her for 0.3 s as she falls.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_is_untouchable_for_a_moment_as_she_falls() {
    let mut b = field(0, 1, &[]);
    let e = enemy(&b);
    let hit = |b: &mut Battle, amount| b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, amount));
    hit(&mut b, 1e7);
    assert!(b.actors()[0].alive);
    hit(&mut b, 1e7);
    advance(&mut b, 7);
    hit(&mut b, 1e7);
    assert!(b.actors()[0].alive, "killed within 0.3 s of falling");
    advance(&mut b, 4);
    assert!(!b.actors()[0].flag(Flag::Invulnerable));
    hit(&mut b, 1e7);
    assert!(!b.actors()[0].alive);
}

// S1 keeps the attack she had when it started.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blazes_ally_burn_keeps_the_attack_of_its_cast() {
    let mut b = field(0, 1, &[]);
    let e = enemy(&b);
    cast(&mut b);
    advance(&mut b, 45);
    atk(&mut b, 0);
    advance(&mut b, 100);
    let hits = burns(&b, e);
    assert!(hits.len() >= 3, "{hits:?}");
    assert!(hits.iter().all(|h| (h.1 - hits[0].1).abs() < 1e-6), "{hits:?}");
}

// Another 烛煌's S1 on the same ally only renews the first one's burn.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_blazes_burn_one_ally_once() {
    let mut b = field(0, 1, &[(9, 5)]);
    let e = enemy(&b);
    atk(&mut b, 1);
    cast_unit(&mut b, 0);
    advance(&mut b, 45);
    cast_unit(&mut b, 1);
    advance(&mut b, 640);
    let hits = burns(&b, e);
    assert!(hits.windows(2).all(|w| w[1].0 - w[0].0 == 30), "{hits:?}");
    assert!(hits.iter().all(|h| (h.1 - hits[0].1).abs() < 1e-6), "{hits:?}");
    // 20 s, renewed 1.5 s in
    assert_eq!(hits.len(), 21, "{hits:?}");
}

// S2: the first hit comes as an enemy steps on the ground, then one a second for that enemy.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn burning_ground_times_each_enemy_from_its_own_step() {
    let mut b = field(1, 2, &[]);
    let (first, late) = (enemy(&b), enemy(&b) + 1);
    let spot = b.actors()[first].position();
    b.reposition_enemy(late, (3., 9.));
    cast(&mut b);
    while burns(&b, first).is_empty() {
        advance(&mut b, 1);
    }
    advance(&mut b, 14);
    let stepped = b.tick;
    b.reposition_enemy(late, spot);
    advance(&mut b, 65);
    let (a, z) = (burns(&b, first), burns(&b, late));
    assert_eq!(a[1].0 - a[0].0, 30, "{a:?}");
    assert!(z[0].0 - stepped <= 1, "stepped on at {stepped}: {z:?}");
    assert_eq!(z[1].0 - z[0].0, 30, "{z:?}");
    assert!(b.actors()[late].buffs().iter().any(|f| f.key == "blaze2:ground"));
    b.reposition_enemy(late, (3., 9.));
    advance(&mut b, 1);
    assert!(b.actors()[late].buffs().iter().all(|f| f.key != "blaze2:ground"), "slowed off the ground");
}

// Two 烛煌s' grounds on one tile burn and slow an enemy once, and the later one takes over when the earlier ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_burning_grounds_burn_an_enemy_once() {
    let mut b = field(1, 1, &[(9, 5)]);
    let e = enemy(&b);
    cast_unit(&mut b, 0);
    cast_unit(&mut b, 1);
    advance(&mut b, 200);
    let hits = burns(&b, e);
    assert!(hits.len() >= 4 && hits.windows(2).all(|w| w[1].0 - w[0].0 == 30), "{hits:?}");
    let slows = |b: &Battle| b.actors()[e].buffs().iter().filter(|f| f.key.starts_with("blaze2:ground") && f.mods() != &Value::Null).count();
    assert_eq!(slows(&b), 1);
    b.end_skill(0);
    let ended = b.tick;
    assert_eq!(slows(&b), 0, "still slowed as the first skill ended");
    let attacks = b.actors()[1].attack_count();
    while b.actors()[1].attack_count() == attacks {
        assert_eq!(slows(&b), 0);
        advance(&mut b, 1);
    }
    advance(&mut b, 32);
    let hits: Vec<_> = burns(&b, e).into_iter().filter(|h| h.0 > ended).collect();
    assert_eq!(slows(&b), 1);
    assert!(hits.len() >= 2 && hits[1].0 - hits[0].0 == 30, "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_quenched_enemy_burns_again_as_it_steps_back() {
    let mut b = field(1, 1, &[(9, 5)]);
    let e = enemy(&b);
    let spot = b.actors()[e].position();
    cast_unit(&mut b, 0);
    cast_unit(&mut b, 1);
    advance(&mut b, 100);
    let mut disarmed = Buff::new("test:disarmed", Value::Null);
    disarmed.persist = true;
    disarmed.flags = json!({"disarm": true});
    b.actor_mut(1).put(disarmed);
    advance(&mut b, 20);
    b.end_skill(0);
    let slowed = |b: &Battle| b.actors()[e].buffs().iter().any(|f| f.key == "blaze2:ground");
    advance(&mut b, 1);
    assert!(!slowed(&b));
    b.reposition_enemy(e, (3., 9.));
    advance(&mut b, 1);
    b.reposition_enemy(e, spot);
    advance(&mut b, 1);
    assert!(slowed(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze2_pays_for_each_complete_second() {
    let mut b = scenario(BLAZE, 2, 1, None, 20, |_| {});
    #[derive(Default, Debug)]
    struct ActiveFrames(usize);
    b.hooks_mut().on_skill_tick.for_unit(0, |b, _, _| {
        b.content_mut().get_or_default::<ActiveFrames>().0 += 1;
    });
    cast(&mut b);
    let hp = b.actors()[0].hp();
    for _ in 0..100 {
        if b.content_mut().get_or_default::<ActiveFrames>().0 == 29 { break; }
        advance(&mut b, 1);
    }
    assert_eq!(b.content_mut().get_or_default::<ActiveFrames>().0, 29);
    assert_eq!(b.actors()[0].hp(), hp);
    advance(&mut b, 1);
    let cost = hp - b.actors()[0].hp();
    assert!(cost > 0.);
    advance(&mut b, 30);
    assert!((hp - b.actors()[0].hp() - cost * 2.).abs() < 1e-6);
}
