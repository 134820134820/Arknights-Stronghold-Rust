use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
struct Hit {
    time: f64,
    source: Option<usize>,
    target: usize,
    amount: f64,
    attack: bool,
    tags: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let hit = Hit {
            time: b.time(),
            source: d.source,
            target,
            amount,
            attack: d.is_attack(),
            tags: d.tags.to_vec(),
        };
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

fn hits(b: &Battle, tag: &str) -> Vec<Hit> {
    let all = &b.content().get::<Hits>().unwrap().0;
    all.iter()
        .filter(|h| tag.is_empty() || h.tags.contains(&tag))
        .cloned()
        .collect()
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn cast_when_ready(b: &mut Battle) {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    crate::cast_field::open(b);
}

/// A second unit beside the one `scenario` places on (9, 6).
fn join(spec: &mut Value, mut unit: Value) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    unit["uid"] = json!(units.len() + 1);
    units.push(unit);
}

fn token(id: &str, col: i32) -> Value {
    json!({"kind":"token","tokenId":id,"ownerUid":1,"row":9,"col":col,"dir":"RIGHT","items":[]})
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

const SKELETON: &str = "token_10043_necras_skeltn";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn morphs_module_raises_attacks_on_blocked_enemies_once() {
    let hit = |module| {
        let mut b = scenario("char_4152_morphs", 2, 1, module, 20, |spec| {
            spec["routes"][0]["start"] = json!([9, 10]);
        });
        cast(&mut b);
        advance(&mut b, 60);
        let j = foes(&b)[0];
        let held = |b: &Battle| b.actors()[j].blocker().is_some_and(|k| b.actors()[k].summon_owner() == Some(0));
        let ghosts: Vec<_> = b.actors().iter().filter(|a| a.alive && a.summon_owner() == Some(0)).map(|a| a.position()).collect();
        for (x, y) in ghosts {
            b.reposition_enemy(j, (x + 0.4, y));
            advance(&mut b, 20);
            if held(&b) {
                break;
            }
        }
        assert!(held(&b));
        watch(&mut b);
        advance(&mut b, 90);
        assert!(held(&b));
        let first = hits(&b, "").into_iter().find(|h| h.attack && h.source == Some(0)).unwrap();
        first.amount / b.actors()[0].attack()
    };
    close(hit(Some("uniequip_002_morphs")) / hit(None), 1.15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_links_strike_as_they_start() {
    let mut b = scenario("char_450_necras", 1, 1, None, 20, |_| {});
    watch(&mut b);
    cast(&mut b);
    let mut linked = None;
    for _ in 0..60 {
        advance(&mut b, 1);
        if linked.is_none() && b.actors()[foes(&b)[0]].buffs().iter().any(|f| f.status_key() == "sleep") {
            linked = Some(b.time());
        }
    }
    let strikes = hits(&b, "necras:s2");
    assert!(strikes[0].time - linked.unwrap() < 0.05, "{linked:?} {strikes:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_crown_leaves_enemies_her_skeletons_block_elsewhere() {
    let mut b = scenario("char_450_necras", 2, 2, None, 20, |spec| {
        spec["players"][0]["units"][0]["col"] = json!(3);
        join(spec, token(SKELETON, 8));
    });
    let [near, far] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(far, (8.3, 9.));
    b.reposition_enemy(near, (4.5, 9.));
    advance(&mut b, 30);
    assert!(b.actors()[far].blocker().is_some_and(|k| b.actors()[k].key() == SKELETON));
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 80);
    let struck: Vec<_> = hits(&b, "necras:s3").iter().map(|h| h.target).collect();
    assert_eq!(struck, [near]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_reaches_only_the_enemy_her_skeleton_blocks() {
    let mut b = scenario("char_450_necras", 1, 6, None, 20, |spec| {
        spec["players"][0]["units"][0]["col"] = json!(3);
        join(spec, token(SKELETON, 8));
    });
    let all = foes(&b);
    for &j in &all {
        b.reposition_enemy(j, (8.3, 9.));
    }
    advance(&mut b, 30);
    let held: Vec<_> = all.iter().copied().filter(|&j| b.actors()[j].blocker().is_some()).collect();
    assert!(!held.is_empty() && held.len() < all.len(), "{held:?}");
    // The others lead the way to the goal.
    for &j in all.iter().filter(|j| !held.contains(j)) {
        b.reposition_enemy(j, (7.7, 9.));
    }
    watch(&mut b);
    advance(&mut b, 120);
    let struck: Vec<_> = hits(&b, "").iter().filter(|h| h.source == Some(0)).map(|h| h.target).collect();
    assert!(!struck.is_empty());
    assert!(struck.iter().all(|j| held.contains(j)), "{struck:?} {held:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_upgrades_extend_only_the_special_skeletons_skill() {
    let mut b = scenario("char_450_necras", 2, 12, None, 60, |_| {});
    let all = foes(&b);
    let mut ranges = std::collections::BTreeMap::new();
    for wave in all[..8].chunks(4) {
        for &j in wave {
            b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 200_000.));
        }
        advance(&mut b, 30);
        cast_when_ready(&mut b);
        for _ in 0..150 {
            advance(&mut b, 1);
            for j in 0..b.actors().len() {
                let up = b.actors()[j].buffs().iter().find(|f| f.key == "necras:dragonUp");
                if let Some(up) = up {
                    ranges.insert(up.mods().to_string(), b.range_tiles_of(j).count());
                }
            }
        }
    }
    assert!(ranges.len() >= 3);
    let tiles: std::collections::BTreeSet<_> = ranges.values().collect();
    assert_eq!(tiles.len(), 1, "{ranges:?}");
    // The skill's own range is a tile longer with every third upgrade.
    let dragon = (0..b.actors().len()).find(|&j| has(&b, j, "necras:dragonUp")).unwrap();
    let (x, y) = b.actors()[dragon].position();
    watch(&mut b);
    for (n, &j) in all[8..].iter().enumerate() {
        b.reposition_enemy(j, (x + 1. + n as f64, y));
    }
    advance(&mut b, 900);
    let struck: std::collections::BTreeSet<_> =
        hits(&b, "summon").iter().filter(|h| h.tags.contains(&"skill")).map(|h| h.target - all[8]).collect();
    assert_eq!(struck.len(), 4);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_s3_attack_keeps_the_mark_and_only_stuns() {
    let mut b = scenario(TOCKA, 2, 1, None, 20, |_| {});
    watch(&mut b);
    cast_when_ready(&mut b);
    b.actor_mut(0).put(Buff::new("tocka:snow", Value::Null));
    let j = foes(&b)[0];
    let mut stunned = false;
    for _ in 0..90 {
        advance(&mut b, 1);
        stunned |= b.actors()[j].flag(simcore_engine::engine::Flag::Stun);
        if !b.actors()[0].active {
            break;
        }
    }
    assert!(stunned);
    assert!(has(&b, 0, "tocka:snow"));
    assert!(hits(&b, "tocka:snow").is_empty());
}

const TOCKA: &str = "chess_char_5_25_a";

fn ally(id: &str, row: i32, col: i32, skill: usize) -> Value {
    json!({"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":skill,"potential":1})
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_s3_prefers_an_ally_whose_skill_is_not_running() {
    let mut b = scenario(TOCKA, 2, 1, None, 20, |spec| {
        join(spec, ally("chess_char_4_02_a", 10, 7, 2));
        join(spec, ally("chess_char_4_02_a", 11, 7, 2));
    });
    let holder = |b: &Battle| (0..b.actors().len()).find(|&j| has(b, j, "tocka:s3:1"));
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    b.gain_skill_points(1, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
    assert!(b.actors()[1].active);
    // The running skill has the fuller bar.
    b.gain_skill_points(1, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let order = (b.actors()[1].skill_point_ratio(), b.actors()[2].skill_point_ratio());
    assert!(order.0 > order.1, "{order:?}");
    cast_when_ready(&mut b);
    advance(&mut b, 2);
    assert!(b.actors()[1].active);
    assert_eq!(holder(&b), Some(2), "{order:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_s1_shield_uses_the_attack_at_the_mark() {
    let shield = |late: f64| {
        let mut b = scenario(TOCKA, 0, 1, None, 20, |spec| join(spec, ally("chess_char_1_06_a", 9, 5, 1)));
        cast(&mut b);
        let mut marked = None;
        for _ in 0..90 {
            advance(&mut b, 1);
            marked = (0..b.actors().len()).find(|&j| has(&b, j, "tocka:s1:1"));
            if marked.is_some() {
                break;
            }
        }
        let holder = marked.unwrap();
        assert!(b.actors()[holder].buffs().iter().any(|f| f.status_key() == "tocka:s1"));
        b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct":late})));
        let foe = foes(&b)[0];
        b.deal_damage(holder, crate::support::ordinary_damage(Some(foe), DamageType::Phys, 10.));
        let buffs = b.actors()[holder].buffs();
        buffs.iter().find(|f| f.key.starts_with("tocka:s1:barrier:")).unwrap().absorption()
    };
    let plain = shield(0.);
    assert!(plain > 0.);
    close(shield(1.), plain);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_s3_moving_on_arms_the_snow() {
    let mut b = scenario(TOCKA, 2, 1, None, 20, |spec| {
        join(spec, ally("chess_char_4_02_a", 10, 7, 2));
        join(spec, ally("chess_char_4_02_a", 11, 7, 2));
    });
    let holder = |b: &Battle| (0..b.actors().len()).find(|&j| has(b, j, "tocka:s3:1"));
    cast_when_ready(&mut b);
    advance(&mut b, 2);
    let first = holder(&b).unwrap();
    b.end_skill(0);
    advance(&mut b, 60);
    b.actor_mut(0).remove("tocka:snow");
    cast_when_ready(&mut b);
    assert!(holder(&b).is_some_and(|j| j != first));
    assert!(has(&b, 0, "tocka:snow"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn radian_tower_joins_in_without_spending_its_own_attack() {
    const TOWER: &str = "token_10053_radian_tower3";
    let mut b = scenario("char_4195_radian", 2, 1, None, 20, |spec| {
        spec["players"][0]["units"][0]["col"] = json!(2);
        join(spec, token(TOWER, 6));
        join(spec, token(TOWER, 4));
    });
    let foe = foes(&b)[0];
    b.reposition_enemy(foe, (9., 9.));
    advance(&mut b, 60);
    watch(&mut b);
    let mut busy = 0;
    for _ in 0..150 {
        advance(&mut b, 1);
        busy += usize::from(b.actors()[2].attack_cooldown() > 1e-9);
    }
    let from = |i| hits(&b, "").iter().filter(|h| h.source == Some(i)).count();
    assert!(from(1) > 1 && from(2) > 1);
    assert_eq!(busy, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn malist_s2_fires_the_body_and_the_funnel_twice_each() {
    let mut b = scenario("chess_char_3_24_b", 1, 1, None, 21, |_| {});
    watch(&mut b);
    let held = |b: &Battle| b.actors()[0].funnel_target().unwrap().1;
    let before = held(&b);
    cast(&mut b);
    while hits(&b, "funnel").len() < 2 {
        advance(&mut b, 1);
    }
    let all = hits(&b, "");
    assert_eq!(all.len(), 4, "{all:?}");
    assert!(all[3].time - all[0].time < 0.5);
    let step = b.actors()[0].funnel_profile().unwrap().increment;
    close((held(&b) - before) / step, 2.);
}

const VEEN: &str = "chess_char_4_04_b";

fn bounces(b: &Battle) -> Vec<Hit> {
    hits(b, "veenBounce")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn veen_bounces_to_the_enemy_it_has_hit_least() {
    let mut b = scenario(VEEN, 2, 3, None, 20, |spec| {
        spec["routes"][0]["start"] = json!([9, 11]);
    });
    let all = foes(&b);
    // She stores energy, a bounce each, while nobody is near.
    advance(&mut b, 450);
    for (&j, x) in all.iter().zip([7., 7.6, 8.4]) {
        b.reposition_enemy(j, (x, 9.));
    }
    watch(&mut b);
    cast_when_ready(&mut b);
    advance(&mut b, 240);
    let main = hits(&b, "veen").into_iter().find(|h| !h.tags.contains(&"dot")).unwrap();
    let mut chain = vec![main.target];
    chain.extend(bounces(&b).iter().map(|h| h.target));
    assert!(chain.len() > 6, "{chain:?}");
    let mut counts = std::collections::HashMap::new();
    for pair in chain.windows(2) {
        *counts.entry(pair[0]).or_insert(0) += 1;
        assert_ne!(pair[0], pair[1]);
        let least = all.iter().filter(|&&j| j != pair[0]).map(|j| counts.get(j).copied().unwrap_or(0)).min();
        assert_eq!(counts.get(&pair[1]).copied().unwrap_or(0), least.unwrap(), "{chain:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn veen_picks_the_next_enemy_as_it_hits_and_flies_to_it() {
    let mut b = scenario(VEEN, 2, 2, None, 20, |_| {});
    let [a, z] = foes(&b)[..] else { panic!() };
    b.reposition_enemy(a, (7., 9.));
    b.reposition_enemy(z, (8.2, 9.));
    watch(&mut b);
    cast(&mut b);
    for _ in 0..200 {
        advance(&mut b, 1);
        if let Some(first) = hits(&b, "").last() {
            let (at, from) = (first.time, first.target);
            let next = if from == a { z } else { a };
            advance(&mut b, 3);
            // Out of reach now, but chosen already.
            b.reposition_enemy(next, (10., 9.));
            advance(&mut b, 45);
            let hit = &bounces(&b)[0];
            assert_eq!(hit.target, next);
            assert!(hit.time - at > 0.8, "{}", hit.time - at);
            return;
        }
    }
    panic!("no hit");
}

const LOGOS: &str = "chess_char_6_08_a";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_talent_shots_rend_the_soul_too() {
    let mut b = scenario(LOGOS, 0, 1, None, 20, |_| {});
    let j = foes(&b)[0];
    watch(&mut b);
    for _ in 0..900 {
        b.actor_mut(j).remove("logos:soulRend");
        let before = hits(&b, "").len();
        advance(&mut b, 1);
        let new = &hits(&b, "")[before..];
        if !new.is_empty() && new.iter().all(|h| h.tags.contains(&"logosLexicon")) {
            assert!(has(&b, j, "logos:soulRend"));
            return;
        }
    }
    panic!("no talent shot");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_cannot_clear_shots_while_stunned() {
    for stunned in [false, true] {
        let mut b = scenario(LOGOS, 2, 1, None, 20, |_| {});
        cast_when_ready(&mut b);
        let j = foes(&b)[0];
        b.projectile_from(j, (7., 9.), 0, 0.01, true, |_, _, _, _| {});
        advance(&mut b, 5);
        if stunned {
            assert!(b.status(j, 0, Status::Stun, 5.));
        }
        b.end_skill(0);
        let mut left = 0;
        b.edit_projectiles(|shot| {
            left += usize::from(shot.source == Some(j));
            true
        });
        assert_eq!(left, usize::from(stunned));
    }
}

const GLOW: &str = "char_377_gdglow";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gdglow_drones_keep_their_ramp_across_skills_and_blasts() {
    let mut b = scenario(GLOW, 2, 1, None, 20, |_| {});
    advance(&mut b, 200);
    let held = b.actors()[0].funnel_target().unwrap().1;
    let ramp = b.actors()[0].funnel_profile().unwrap();
    assert!(held > ramp.initial + ramp.increment);
    watch(&mut b);
    cast(&mut b);
    let mut blasted = false;
    for _ in 0..900 {
        advance(&mut b, 1);
        blasted |= !hits(&b, "gdglow:blast").is_empty();
        if !b.actors()[0].active {
            break;
        }
    }
    assert!(blasted);
    let drones = hits(&b, "gdglow:drone");
    let least = drones.iter().map(|h| h.amount).fold(f64::INFINITY, f64::min);
    let first = drones[0].time;
    assert!(drones.iter().filter(|h| h.time == first).any(|h| h.amount > least * 1.5));
    assert!(drones.iter().filter(|h| h.time > first).all(|h| h.amount > least * 1.01), "{drones:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gdglow_s3_drones_take_the_target_of_the_next_cast() {
    let mut b = scenario(GLOW, 2, 3, None, 20, |_| {});
    let all = foes(&b);
    for (&j, x) in all.iter().zip([7., 8., 9.]) {
        b.reposition_enemy(j, (x, 9.));
    }
    cast(&mut b);
    watch(&mut b);
    let first = loop {
        advance(&mut b, 1);
        if let Some(h) = hits(&b, "").first() {
            break h.target;
        }
    };
    b.actor_mut(first).set_current_hp(1.);
    b.deal_damage(first, crate::support::ordinary_damage(Some(0), DamageType::True, 1e6));
    advance(&mut b, 5);
    let rest: Vec<_> = all.iter().copied().filter(|&j| j != first).collect();
    // The farther one takes the lead before the next cast.
    b.reposition_enemy(rest[1], (6.8, 9.));
    let known = hits(&b, "").len();
    advance(&mut b, 45);
    let next = &hits(&b, "gdglow:drone");
    assert!(hits(&b, "").len() > known);
    assert_eq!(next.last().unwrap().target, rest[1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drones_follow_a_change_of_attack_speed_mid_shot() {
    for (id, skill, tag) in [(GLOW, 2, "skill"), ("chess_char_3_08_b", 1, "kjera:drone")] {
        let mut b = scenario(id, skill, 1, None, 20, |_| {});
        cast_when_ready(&mut b);
        watch(&mut b);
        while hits(&b, tag).is_empty() {
            advance(&mut b, 1);
        }
        let start = hits(&b, tag)[0].time;
        let before = b.actors()[0].attack_period();
        advance(&mut b, 10);
        b.actor_mut(0).put(Buff::new("test:aspd", json!({"aspd":200})));
        advance(&mut b, 40);
        let after = b.actors()[0].attack_period();
        let next = hits(&b, tag).iter().find(|h| h.time > start + 1e-6).unwrap().time;
        let expected = 10. / 30. + (1. - 10. / 30. / before) * after;
        assert!((next - start - expected).abs() < 0.07, "{id} {} {expected}", next - start);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_excludes_other_casters_marks() {
    let mut b = scenario(TOCKA, 0, 1, None, 20, |spec| {
        join(spec, ally("chess_char_1_06_a", 9, 5, 1));
    });
    for j in [0, 1] {
        let mut mark = Buff::new_status_as("tocka:s1:2", "tocka:s1", Value::Null);
        mark.source = Some(1);
        b.actor_mut(j).put(mark);
    }
    cast(&mut b);
    advance(&mut b, 60);
    assert!(!(0..2).any(|j| has(&b, j, "tocka:s1:1")));
}
