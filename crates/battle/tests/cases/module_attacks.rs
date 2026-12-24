use crate::operator_field::{advance, cast, close, enemy, losses, scenario, setup};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_clemnt_s2_splash_keeps_primary_scale_and_target_cap() {
    let mut b = setup("chess_char_6_04_b", 1, 7, None, 30);
    cast(&mut b);
    for _ in 0..160 {
        let hp: Vec<_> = b.actors().iter().map(|a| a.hp()).collect();
        support::step(&mut b).unwrap();
        let damage: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_enemy())
            .map(|(j, a)| hp[j] - a.hp())
            .filter(|&d| d > 0.)
            .collect();
        if damage.len() > 1 {
            let expected = b.actors()[0].attack() * 2.3;
            eprintln!("clemnt {damage:?} normal={expected}");
            assert_eq!(damage.len(), 5);
            assert!(
                damage
                    .iter()
                    .all(|d| (d - expected).abs() < 0.01 || (d - expected * 1.5).abs() < 0.01)
            );
            return;
        }
    }
    panic!("missing splash");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_executor_followup_pierces_only_on_the_second_shot() {
    let mut b = scenario(
        "char_1032_excu2",
        1,
        1,
        Some("uniequip_002_excu2"),
        20,
        |s| s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(300),
    );
    let j = enemy(&b);
    cast(&mut b);
    advance(&mut b, 35);
    let atk = b.actors()[0].attack();
    let hits = losses(&mut b, j, 270);
    eprintln!("executor atk={atk} {hits:?}");
    let pair = hits.windows(2).find(|p| p[1].0 == p[0].0 + 3).unwrap();
    close(pair[0].1, atk - 300.);
    close(pair[1].1, atk);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_executor_skill_attack_is_additive_and_expires() {
    for (skill, bonus) in [0.3, 0.6, 1.5].into_iter().enumerate() {
        let mut b = setup("char_1032_excu2", skill, 1, Some("uniequip_003_excu2"), 20);
        let base = b.actors()[0].attack();
        cast(&mut b);
        // Check the module at activation, before S3 spends ammo and gains ATK.
        for _ in 0..35 {
            if b.actors()[0].active {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert!(b.actors()[0].active);
        let opening = base * (1. + bonus + 0.12);
        close(b.actors()[0].attack(), opening);

        let full = b.actors()[0].skill_rounds();
        assert!(full > 0);
        for _ in 0..60 {
            if b.actors()[0].skill_rounds() < full {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.actors()[0].skill_rounds(), full - 1);
        let per_round = if skill == 2 { 0.05 } else { 0. };
        close(b.actors()[0].attack(), opening + base * per_round);
        b.end_skill(0);
        // S3 keeps its own ATK and stacks through the ending clip; the module's share goes with the skill.
        let held = if skill == 2 { bonus + per_round } else { 0. };
        close(b.actors()[0].attack(), base * (1. + held));
        advance(&mut b, 32);
        close(b.actors()[0].attack(), base);
    }
}

fn rain_arrow(module: &str, mass: usize, dist: usize) -> (f64, f64, f64) {
    let mut b = scenario("char_2012_typhon", 2, 1, Some(module), 20, |s| {
        s["routes"][0]["start"] = json!([9, 6 + dist]);
        s["enemyOverrides"]["enemy_1007_slime"]["stats"]["massLevel"] = json!(mass);
    });
    let j = enemy(&b);
    assert_eq!(b.actors()[j].mass(), mass as f64);
    cast(&mut b);
    let mut hits = Vec::new();
    for frame in 1..=180 {
        let hp = b.actors()[j].hp();
        support::step(&mut b).unwrap();
        let damage = hp - b.actors()[j].hp();
        if damage > 0. {
            let (x, y) = b.actors()[0].position();
            let (tx, ty) = b.actors()[j].position();
            hits.push((frame, damage, (tx - x).hypot(ty - y)));
        }
    }
    eprintln!("{module} {mass} {dist} {hits:?}");
    let rain = hits.windows(4).find(|p| p[3].0 == p[0].0 + 9).unwrap();
    (rain[3].1, b.actors()[0].attack(), rain[3].2)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_typhon_rain_scales_starting_at_weight_three() {
    for (mass, ratio) in [(2, 1.), (3, 1.15)] {
        let (amount, atk, _) = rain_arrow("uniequip_002_typhon", mass, 3);
        close(amount, atk * 1.6 * ratio);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_typhon_rain_scales_with_distance() {
    for dist in [3, 4] {
        let (amount, atk, distance) = rain_arrow("uniequip_003_typhon", 2, dist);
        close(amount / atk, 1.6 * (1. + 0.12 * (distance - 1.) / 3.5));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_angel_penetration_stacks_per_hit_then_expires() {
    let mut b = scenario(
        "char_103_angel",
        0,
        2,
        Some("uniequip_003_angel"),
        10,
        |s| {
            s["routes"][0]["start"] = json!([9, 10]);
            s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(400);
        },
    );
    let j = enemy(&b);
    let shoot = |b: &mut Battle, j| {
        let mut hit = DamageEvent::new(Some(0), DamageType::Phys, 1000.);
        hit.is_attack = true;
        b.deal_damage(j, hit)
    };
    let amounts: Vec<_> = (0..28).map(|n| shoot(&mut b, j + n % 2)).collect();
    eprintln!("angel {amounts:?}");
    for (n, amount) in amounts.into_iter().enumerate() {
        close(amount, 600. + n.min(25) as f64 * 10.);
    }
    b.reposition_enemy(j, (1., 9.));
    b.reposition_enemy(j + 1, (1., 9.));
    advance(&mut b, 155);
    close(shoot(&mut b, j), 600.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_mixer_full_stacks_floor_laterano_attack_speed() {
    let mut b = scenario(
        "char_4194_rmixer",
        0,
        1,
        Some("uniequip_002_rmixer"),
        8,
        |s| {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"chess","chessId":"chess_char_6_diy1_b","diy":{"charId":"char_1032_excu2","skillIndex":0},"row":9,"col":3,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":3,"kind":"chess","chessId":"chess_char_6_diy1_b","diy":{"charId":"char_103_angel","skillIndex":0},"row":9,"col":4,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
        },
    );
    assert_eq!(b.actors()[2].nation(), Some("lungmen"));
    assert_eq!(b.actors()[1].nation(), Some("laterano"));
    let mut disarm = simcore_engine::engine::Buff::new("test:disarm", Value::Null);
    disarm.flags = json!({"disarm":true});
    // Start from zero stacks even if deployment already dealt damage.
    b.actor_mut(0).remove("rmixer:t1");
    b.actor_mut(0).put(disarm);
    let j = enemy(&b);
    b.reposition_enemy(j, (1., 9.));
    b.actor_mut(1).put(simcore_engine::engine::Buff::new(
        "test:slow",
        json!({"aspd":-50.}),
    ));
    b.actor_mut(2).put(simcore_engine::engine::Buff::new(
        "test:slow",
        json!({"aspd":-50.}),
    ));
    let other = b.actors()[2].interval();
    let slowed = b.actors()[1].interval();
    assert!(slowed > 1.4);
    for n in 1..=3 {
        b.deal_damage(j, DamageEvent::new(Some(0), DamageType::True, 1.));
        advance(&mut b, 5);
        eprintln!(
            "hit={n} interval={} stacks={:?}",
            b.actors()[1].interval(),
            b.actors()[0]
                .buffs()
                .iter()
                .find(|f| f.key == "rmixer:t1")
                .map(|f| f.stacks)
        );
        close(b.actors()[2].interval(), other);
        close(b.actors()[1].interval(), if n == 3 { 1.3 } else { slowed });
    }
    advance(&mut b, 310);
    assert!(!b.actors()[0].buffs().iter().any(|f| f.key == "rmixer:t1"));
    close(b.actors()[1].interval(), slowed);
}
