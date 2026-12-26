use crate::spell_field::{Landings, cast, enemy, setup, skill_timing, step, watch};
use crate::support;
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_has_a_distinct_first_shot_after_an_empty_magazine() {
    #[derive(Debug, Default)]
    struct Shots(Vec<u32>);
    let mut b = setup(
        support::pack(),
        Some(("char_4117_ray", 2)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
        if i == 0 && skill {
            let now = (b.time() * 30.).round() as u32;
            b.content_mut().get_or_default::<Shots>().0.push(now);
        }
    });
    step(&mut b, 14);
    cast(&mut b);
    let j = enemy(&b);
    watch(&mut b);
    let mut travel = 0;
    let mut gaps = 0;
    for _ in 0..560 {
        let x = b.actors()[j].position().0;
        step(&mut b, 1);
        if b.content()
            .get::<Landings>()
            .is_some_and(|s| s.0.len() == 8)
        {
            if !b.actors()[j].flag(simcore_engine::engine::Flag::Bind) {
                gaps += 1;
            }
            if b.actors()[j].position().0 != x {
                travel += 1;
            }
        }
    }
    let shots = &b.content().get::<Shots>().unwrap().0;
    let delta = shots
        .windows(2)
        .take(9)
        .map(|x| x[1] - x[0])
        .collect::<Vec<_>>();
    assert_eq!(delta, [48, 48, 48, 48, 48, 48, 48, 65, 61], "{shots:?}");
    assert!((4..=5).contains(&gaps) && travel > 0, "{gaps} {travel}");
    assert_eq!(skill_timing("char_4117_ray", 1).unwrap().event, Some(0.4));
}

#[derive(Debug, Default)]
struct RayShots(Vec<(u32, bool)>);

/// Ray fires three shots, her target dies, she reloads while idle, and a second
/// enemy arrives on 600.
fn ray_after_idle_reload(skill: usize) -> Vec<(u32, bool)> {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": "chess_char_6_diy1_a", "row": 9, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6,
        "diy": {"charId": "char_4117_ray", "skillIndex": skill}
    }]);
    spec["routes"][0]["start"] = json!([9, 4]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([0.1, 20.].map(|time| json!({
        "time": time, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0
    })));
    spec["enemyOverrides"] = json!({"enemy_1007_slime":
        {"stats": {"maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001}}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
        if i == 0 {
            let now = (b.time() * 30.).round() as u32;
            b.content_mut()
                .get_or_default::<RayShots>()
                .0
                .push((now, skill));
        }
    });
    step(&mut b, 120);
    let j = enemy(&b);
    let hp = b.actors()[j].max_hp() * 2.;
    b.lose_hp(j, hp, None, &[]);
    step(&mut b, 700);
    b.content().get::<RayShots>().unwrap().0.clone()
}

/// The shot after the reloaded one counts as a first attack again, so it replays the attack's opening
/// clip.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_replays_her_opening_after_the_reloaded_shot() {
    let shots = ray_after_idle_reload(1)
        .into_iter()
        .map(|(t, _)| t)
        .collect::<Vec<_>>();
    // The first engagement keeps its opening and continuation.
    assert_eq!(shots[..3], [18, 63, 111]);
    // The second target arrives at 601 (one prior spawn). After the reloaded
    // shot the next one raises the gun again, 48 rather than 45 ticks later.
    assert_eq!(shots[3..6], [616, 664, 709]);
}

/// Frames from the attack that spends the last round to the skill's end.
fn tail_after_last_round(id: &str, skill: usize) -> i32 {
    use crate::attack_field::{cast, field, op, step};
    let mut b = field(vec![op(id, skill, 4)], 5, 3);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let frame = |b: &simcore_engine::engine::Battle| (b.time() * 30.).round() as i32;
    let mut last = None;
    for _ in 0..3000 {
        let rounds = b.actors()[0].skill_rounds();
        if rounds > 2 {
            b.spend_skill_ammo(0, rounds - 2, None);
        }
        step(&mut b, 1);
        if last.is_none() && b.actors()[0].skill_rounds() == 0 {
            last = Some(frame(&b));
        }
        if !b.actors()[0].active {
            return frame(&b) - last.unwrap();
        }
    }
    panic!("{id} {skill} never ended")
}

/// The skill lasts for the rest of the attack clip after its last strike. Wisdel's and Typhon's end at an event of the
/// clip, Ch'en the Holungday's S1 with the round.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_ammo_skill_runs_to_the_end_of_its_last_attack() {
    for (id, skill, frames) in [
        ("char_1015_aglna2", 2, 30),
        ("char_1041_angel2", 0, 32),
        ("char_1041_angel2", 2, 35),
        ("char_4229_aphris", 2, 48),
        ("chess_char_3_07_b", 1, 51),
        ("char_1013_chen2", 0, 0),
        ("char_1013_chen2", 1, 51),
        ("char_1032_excu2", 1, 25),
        ("char_4039_horn", 1, 22),
        ("chess_char_4_14_b", 2, 53),
        ("char_1052_kalts2", 1, 71),
        ("chess_char_6_15_b", 0, 24),
        ("char_2012_typhon", 2, 33),
        ("char_1035_wisdel", 2, 30),
    ] {
        assert_eq!(tail_after_last_round(id, skill), frames, "{id} {}", skill + 1);
    }
}

/// 余 S2 and 蕾缪安 S1: the skill ends on the frame after the last round
/// lands, before the clip does or after it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_landing_of_the_last_round_ends_the_skill() {
    use crate::attack_field::{cast, field, op, step};
    use simcore_engine::engine::Battle;
    #[derive(Debug, Default)]
    struct Landed(u32);
    for (id, skill, name) in [("char_4194_rmixer", 1, "skchr_rmixer_2"), ("chess_char_6_18_b", 0, "skchr_lemuen_1")] {
        let mut flights = Vec::new();
        for distance in [1, 3] {
            let mut b = field(vec![op(id, skill, 4)], 4 + distance, 1);
            assert_eq!(b.actors()[0].skill_definition().unwrap().id, name);
            cast(&mut b);
            crate::cast_field::open(&mut b);
            b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - 1, None);
            b.hooks_mut().on_damage_applied.on(0, false, |b: &mut Battle, _, hit, _, _| {
                if hit.source == Some(0) {
                    let tick = b.tick;
                    b.content_mut().get_or_default::<Landed>().0 = tick;
                }
            });
            while b.actors()[0].skill_rounds() > 0 {
                step(&mut b, 1);
            }
            let fired = b.tick;
            while b.actors()[0].active {
                step(&mut b, 1);
                assert!(b.tick < fired + 200);
            }
            // The tick counts up as a frame ends.
            let landed = b.content().get::<Landed>().unwrap().0;
            assert_eq!(b.tick - 1, landed + 1, "{name} {distance}");
            flights.push(landed + 1 - fired);
        }
        assert!(flights[0] > 0 && flights[1] > flights[0], "{name} {flights:?}");
    }
}

/// A stun ends the last attack, and the skill with it; a round gained meanwhile keeps the skill going.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_last_attack_cut_short_ends_the_ammo_skill() {
    use crate::attack_field::{cast, field, op, step};
    for stunned in [true, false] {
        let mut b = field(vec![op("chess_char_3_07_b", 1, 4)], 5, 1);
        cast(&mut b);
        crate::cast_field::open(&mut b);
        b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - 1, None);
        while b.actors()[0].skill_rounds() > 0 {
            step(&mut b, 1);
        }
        step(&mut b, 5);
        assert!(b.actors()[0].active);
        if stunned {
            crate::cast_field::control(&mut b);
            step(&mut b, 2);
        } else {
            b.actor_mut(0).add_ammo(1);
            step(&mut b, 60);
        }
        assert_eq!(b.actors()[0].active, !stunned);
    }
}

/// A counter is a round: none is left while the last attack plays out.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn no_counter_after_the_last_round() {
    use crate::attack_field::{cast, field, op, step};
    use simcore_engine::engine::DamageEvent;
    use simcore_model::unit_content::DamageType;
    let mut b = field(vec![op("char_4194_rmixer", 2, 4)], 5, 1);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    let hurt = |b: &mut simcore_engine::engine::Battle| {
        let before = b.actors()[0].attack_count();
        b.deal_damage(0, DamageEvent::new(Some(1), DamageType::True, 1.));
        b.actors()[0].attack_count() - before
    };
    b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - 1, None);
    assert_eq!(hurt(&mut b), 1);
    let mut strikes = 0;
    while b.actors()[0].active {
        step(&mut b, 1);
        strikes += hurt(&mut b);
    }
    assert_eq!(strikes, 0);
}

/// Frames from `spend` to the skill's end.
fn frames_to_end(b: &mut simcore_engine::engine::Battle, spend: impl FnOnce(&mut simcore_engine::engine::Battle)) -> u32 {
    let from = b.tick;
    spend(b);
    while b.actors()[0].active {
        crate::attack_field::step(b, 1);
        assert!(b.tick < from + 300);
    }
    b.tick - from
}

/// A magazine of `rounds`, opened.
fn opened(id: &str, skill: usize, foe: i32, rounds: usize) -> simcore_engine::engine::Battle {
    use crate::attack_field::{cast, field, op};
    let mut b = field(vec![op(id, skill, 4)], foe, 1);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - rounds, None);
    b
}

/// 余 S3: a counter lasts one interval with a target or without; the skill ends the frame after.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_last_counter_holds_the_skill_for_its_interval_even_without_a_target() {
    use simcore_engine::engine::DamageEvent;
    use simcore_model::unit_content::DamageType;
    for foe in [5, 12] {
        let mut b = opened("char_4194_rmixer", 2, foe, 1);
        let k = b.actors()[0].skill_definition().unwrap();
        assert_eq!(k.id, "skchr_rmixer_3");
        // A counter's interval is 30% of the attack interval.
        let interval = b.actors()[0].interval() * 0.3;
        let volleys = b.actors()[0].attack_count();
        b.after_effect(0.1, false, |b| {
            b.deal_damage(0, DamageEvent::new(Some(1), DamageType::True, 1.));
        });
        while b.actors()[0].skill_rounds() > 0 {
            crate::attack_field::step(&mut b, 1);
        }
        assert_eq!(b.actors()[0].attack_count(), volleys + 1);
        assert!(b.actors()[0].active);
        let expected = simcore_model::math::round_half_even(interval * 30.) as u32;
        assert_eq!(frames_to_end(&mut b, |_| {}), expected, "enemy at {foe}");
    }
}

/// 余 S2 pays for a fatal hit with a round, which waits for no attack; it also stops one while the
/// last attack plays out with no round left.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rounds_paid_for_a_fatal_hit_end_the_skill_on_its_next_tick() {
    use simcore_engine::engine::DamageEvent;
    use simcore_model::unit_content::DamageType;
    let fatal = |b: &mut simcore_engine::engine::Battle| {
        let hp = b.actors()[0].max_hp() * 100.;
        b.deal_damage(0, DamageEvent::new(Some(1), DamageType::True, hp));
        assert!(b.actors()[0].alive && b.actors()[0].active);
        b.actor_mut(0).add_ammo(5);
        assert_eq!(b.actors()[0].skill_rounds(), 0);
    };
    let mut b = opened("char_4194_rmixer", 1, 12, 5);
    assert_eq!(b.actors()[0].skill_definition().unwrap().id, "skchr_rmixer_2");
    assert_eq!(frames_to_end(&mut b, fatal), 1);

    let mut b = opened("char_4194_rmixer", 1, 5, 1);
    while b.actors()[0].skill_rounds() > 0 {
        crate::attack_field::step(&mut b, 1);
    }
    assert!(b.actors()[0].active);
    assert_eq!(frames_to_end(&mut b, fatal), 1);
}

/// The ship's rockets have no clip and no cooldown. Nothing more is launched on the way out.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_last_salvo_ends_the_skill_two_frames_after_its_launch() {
    use simcore_engine::engine::DamageEvent;
    use simcore_model::unit_content::DamageType;
    let mut b = opened("chess_char_6_04_a", 2, 5, 1);
    assert_eq!(b.actors()[0].skill_definition().unwrap().id, "skchr_clemnt_3");
    let burst = |b: &mut simcore_engine::engine::Battle| {
        let mut hit = DamageEvent::new(Some(0), DamageType::Element, 2000.);
        hit.element = Some("erosion");
        b.deal_damage(1, hit);
    };
    burst(&mut b);
    while b.actors()[0].skill_rounds() > 0 {
        crate::attack_field::step(&mut b, 1);
    }
    assert_eq!(frames_to_end(&mut b, burst), 2);
}

/// An enemy that takes rounds does it the same way: the skill she empties ends without its attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rounds_stolen_by_an_enemy_end_the_skill_on_its_next_tick() {
    use crate::attack_field::{cast, op, scenario};
    use simcore_engine::engine::DamageEvent;
    use simcore_model::unit_content::DamageType;
    let mut b = scenario(vec![op("char_4194_rmixer", 1, 4)], "enemy_10084_hlegle", 12, 1);
    cast(&mut b);
    crate::cast_field::open(&mut b);
    b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - 1, None);
    let frames = frames_to_end(&mut b, |b| {
        let mut hit = DamageEvent::new(Some(enemy(b)), DamageType::Phys, 1.);
        hit.is_attack = true;
        b.deal_damage(0, hit);
        assert_eq!(b.actors()[0].skill_rounds(), 0);
        assert!(b.actors()[0].active);
    });
    assert_eq!(frames, 1);
}
