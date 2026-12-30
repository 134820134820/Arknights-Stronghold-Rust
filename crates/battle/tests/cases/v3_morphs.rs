use crate::support;

use serde_json::{Value, json};
use simcore::{field::FieldInput, pack::Pack};
use simcore_engine::engine::{Battle, Flag, HealOptions, SpGainOptions, SpSource};
use simcore_model::combat::{DamageType, Status};

const TOKEN: &str = "token_10073_morphs_ghost";

fn spec(chess: &str, skill: usize) -> Value {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"][0] = json!({
        "uid": 1, "kind": "chess", "chessId": chess, "row": 10, "col": 3, "dir": "RIGHT",
        "items": [], "potential": 6, "diy": {"charId":"char_4152_morphs", "skillIndex":skill}
    });
    spec["players"][0]["units"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "uid": 2, "kind": "chess", "chessId": "chess_char_1_10_a", "row": 10, "col": 1,
            "dir": "RIGHT", "items": [], "skillIndex": 1, "potential": 6
        }));
    spec["routes"][0]["start"] = json!([10, 5]);
    spec["spawns"][0]["time"] = json!(0.1);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"] =
        json!({"maxHp": 18000, "atk": 0, "moveSpeed": 0.05});
    spec
}

fn field(pack: &Pack, chess: &str, skill: usize) -> Battle {
    let mut spec = spec(chess, skill);
    if skill == 0 {
        spec["spawns"][0]["count"] = json!(8);
        spec["spawns"][0]["interval"] = json!(0.2);
    } else if skill == 1 {
        spec["spawns"][0]["interval"] = json!(0.2);
    }
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data).unwrap()
}

fn step(b: &mut Battle, count: usize) {
    for _ in 0..count {
        support::step(b).unwrap();
    }
}

fn carltons(b: &Battle) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            (a.alive && a.summon_owner() == Some(0) && a.key() == TOKEN).then_some(i)
        })
        .collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_resolves_all_skills_and_executes_both_forms() {
    let pack = support::pack();
    for chess in ["chess_char_5_diy1_a", "chess_char_5_diy1_b"] {
        for skill in 0..3 {
            let mut b = field(pack, chess, skill);
            step(&mut b, 10);
            let enemy = b
                .actors()
                .iter()
                .position(|a| a.alive && a.is_enemy())
                .unwrap();
            let hp = b.actors()[enemy].current_hp();
            b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            step(&mut b, 55);
            assert_eq!(b.actors()[0].skill_casts(), 1, "{chess} skill {skill}");
            assert!(b.actors()[enemy].current_hp() < hp, "{chess} skill {skill}");
            if skill == 1 {
                b.actor_mut(enemy).set_position((8., 10.));
                assert!(!b.in_current_range(0, enemy));
                let neighbor = b
                    .actors()
                    .iter()
                    .enumerate()
                    .find_map(|(j, a)| (j != enemy && a.alive && a.is_enemy()).then_some(j))
                    .unwrap();
                b.actor_mut(neighbor).set_position((8.5, 10.));
                b.status(0, enemy, Status::Sleep, 3.);
                b.status(0, neighbor, Status::Sleep, 3.);
                step(&mut b, 4);
                assert!(
                    b.actors()[enemy]
                        .buffs()
                        .iter()
                        .any(|buff| buff.key == "nightmare")
                );
                let threshold = b.actors()[enemy].max_hp() * 0.4;
                let mut hit = crate::support::ordinary_damage(Some(enemy), DamageType::True, threshold);
                hit.ignore_sleep = true;
                b.deal_damage(enemy, hit);
                let before_burst = b.actors()[enemy].current_hp();
                let neighbor_hp = b.actors()[neighbor].current_hp();
                assert!(
                    !b.actors()[enemy]
                        .buffs()
                        .iter()
                        .any(|buff| buff.key == "nightmare")
                );
                step(&mut b, 2);
                assert!(b.actors()[enemy].current_hp() < before_burst);
                // The wake burst skips sleeping units. The neighbour in 噩梦 is awake and takes the hit.
                assert!(b.actors()[neighbor].current_hp() < neighbor_hp);
            }
            if skill == 2 {
                let spawned = carltons(&b);
                assert_eq!(spawned.len(), 4, "{chess}");
                // After the mode reset, the first automatic attack can
                // already have damaged a Carlton. Make the intended recipient lowest.
                for &j in &spawned {
                    let max = b.actors()[j].max_hp();
                    b.actor_mut(j).set_current_hp(max);
                }
                let low = spawned[0];
                b.actor_mut(low).set_current_hp(1000.);
                let host_hp = b.actors()[0].current_hp();
                let atk = 1000. + b.actors()[0].defense();
                b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Phys, atk));
                assert!((b.actors()[0].current_hp() - (host_hp - 100.)).abs() < 1e-6);
                assert!((b.actors()[low].current_hp() - 100.).abs() < 1e-6);
                assert!(b.move_redeploy(1, b.actors()[spawned[1]].tile(), false));
                assert!(!b.actors()[spawned[1]].alive);
                b.end_skill(0);
                assert!(!b.move_redeploy(1, b.actors()[spawned[2]].tile(), false));
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_fights_a_field_to_settlement() {
    let pack = support::pack();
    let mut spec = spec("chess_char_5_diy1_b", 2);
    spec["timeLimit"] = json!(15);
    let seed = spec["seed"].as_u64().unwrap() as u32;
    let players = spec["players"].as_array().unwrap().clone().into();
    let spawns = spec["spawns"].as_array().unwrap().clone().into();
    let native = FieldInput::new(spec.into(), seed, players, spawns);
    let mut b = native.prepare(pack).unwrap().build().unwrap();
    for _ in 0..475 {
        if b.result().is_some() {
            break;
        }
        b.step().unwrap();
    }
    assert!(b.take_settlement().is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_s1_fatal_layer_loss_queues_another_carlton() {
    let pack = support::pack();
    let mut b = field(pack, "chess_char_5_diy1_a", 0);
    step(&mut b, 45);
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| (a.is_enemy() && a.alive).then_some(j))
        .collect();
    for &j in enemies.iter().take(5) {
        b.kill_wave_actor(j, Some(0));
        step(&mut b, 4);
    }
    let carltons = carltons(&b);
    assert_eq!(carltons.len(), 4);
    let upgraded = *carltons
        .iter()
        .find(|&&j| b.actors()[j].block_capacity() == 2.)
        .unwrap();
    for &j in &carltons {
        if j != upgraded {
            b.withdraw_token(j);
        }
    }
    b.actor_mut(upgraded).set_current_hp(1.);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    step(&mut b, 36);
    assert_eq!(b.actors()[0].skill_casts(), 1);
    assert!(b.actors()[upgraded].alive);
    assert_eq!(b.actors()[upgraded].block_capacity(), 1.);
    assert_eq!(self::carltons(&b).len(), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_upgrade_holds_one_layer_per_carlton() {
    // A Carlton can be upgraded once. When every Carlton is upgraded, an upgrade still picks one but only
    // refills its HP.
    let pack = support::pack();
    let mut spec = spec("chess_char_5_diy1_a", 0);
    spec["spawns"][0]["count"] = json!(12);
    spec["spawns"][0]["interval"] = json!(0.2);
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 45);
    let kill_next = |b: &mut Battle| {
        let j = loop {
            if let Some(j) = b.actors().iter().position(|a| a.is_enemy() && a.alive) {
                break j;
            }
            step(b, 1);
        };
        b.kill_wave_actor(j, Some(0));
        step(b, 4);
    };
    for _ in 0..8 {
        kill_next(&mut b);
    }
    let spawned = carltons(&b);
    assert_eq!(spawned.len(), 4);
    for &j in &spawned {
        assert_eq!(
            b.actors()[j].block_capacity(),
            2.,
            "Carlton {j} has one layer"
        );
    }
    let hurt = spawned[0];
    b.actor_mut(hurt).set_current_hp(1.);
    for _ in 0..2 {
        kill_next(&mut b);
    }
    for &j in &carltons(&b) {
        assert_eq!(
            b.actors()[j].block_capacity(),
            2.,
            "Carlton {j} stays at one layer"
        );
    }
    assert_eq!(b.actors()[hurt].current_hp(), b.actors()[hurt].max_hp());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_carlton_is_heal_free() {
    // A Carlton cannot be healed.
    let pack = support::pack();
    let mut b = field(pack, "chess_char_5_diy1_a", 0);
    step(&mut b, 45);
    let j = b
        .actors()
        .iter()
        .position(|a| a.is_enemy() && a.alive)
        .unwrap();
    b.kill_wave_actor(j, Some(0));
    step(&mut b, 4);
    let token = carltons(&b)[0];
    b.actor_mut(token).set_current_hp(100.);
    let healed = b.heal_with_options(
        1,
        token,
        500.,
        HealOptions {
            self_heal: false,
            ..HealOptions::SELF
        },
    );
    assert_eq!(healed, 0.);
    assert_eq!(b.actors()[token].current_hp(), 100.);
}

fn launch_crash() -> (Battle, usize, usize) {
    let pack = support::pack();
    let mut b = field(pack, "chess_char_5_diy1_a", 0);
    // All eight enemies are out after 1.5 s.
    step(&mut b, 60);
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| (a.is_enemy() && a.alive).then_some(j))
        .collect();
    assert_eq!(enemies.len(), 8);
    for &j in &enemies[2..] {
        b.kill_wave_actor(j, Some(0));
    }
    step(&mut b, 8);
    let spawned = carltons(&b);
    let token = spawned[0];
    for &j in &spawned[1..] {
        b.withdraw_token(j);
    }
    // Nothing can kill it before its entrance is over.
    while b.actors()[token].is_entering() {
        step(&mut b, 1);
    }
    let (row, col) = b.actors()[token].tile();
    let (inside, outside) = (enemies[0], enemies[1]);
    // Two tiles straight ahead: inside x-1, outside a 1.5 radius.
    b.actor_mut(inside)
        .set_position((f64::from(col + 2), f64::from(row)));
    // Manhattan distance 3: outside x-1.
    b.actor_mut(outside)
        .set_position((f64::from(col + 2), f64::from(row + 1)));
    // It may have grown layers meanwhile: each takes one lethal hit.
    while b.actors()[token].alive {
        let lethal = b.actors()[token].current_hp() * 10.;
        b.deal_damage(
            token,
            crate::support::ordinary_damage(Some(inside), DamageType::True, lethal),
        );
    }
    (b, inside, outside)
}

fn has_crash(b: &Battle, j: usize) -> bool {
    b.actors()[j]
        .buffs()
        .iter()
        .any(|buff| buff.key == "morphs:hazard")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_crash_picks_from_the_x1_diamond() {
    let (mut b, inside, outside) = launch_crash();
    let mut hit = false;
    for _ in 0..40 {
        step(&mut b, 1);
        assert!(!has_crash(&b, outside));
        hit |= has_crash(&b, inside);
    }
    assert!(hit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_nightmare_only_stops_the_enemy() {
    // Nightmare only stops the enemy from acting: it can still be damaged, targeted and blocked.
    // It also makes the enemy immune to sleep.
    let pack = support::pack();
    let mut b = field(pack, "chess_char_5_diy1_a", 1);
    step(&mut b, 10);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    step(&mut b, 55);
    assert_eq!(b.actors()[0].skill_casts(), 1);
    let enemy = b
        .actors()
        .iter()
        .position(|a| {
            a.alive
                && a.is_enemy()
                && a.blocker.is_none()
                && !a.flag(Flag::Stun)
                && !a.buffs().iter().any(|buff| buff.key == "nightmare")
        })
        .unwrap();
    // A tile of its own, between the spawn crowd and 莫菲丝.
    b.actor_mut(enemy).set_position((4., 10.));
    assert!(b.status(0, enemy, Status::Sleep, 3.));
    step(&mut b, 2);
    let nightmare = |b: &Battle| {
        b.actors()[enemy]
            .buffs()
            .iter()
            .any(|buff| buff.key == "nightmare")
    };
    assert!(nightmare(&b));
    let a = &b.actors()[enemy];
    assert!(!a.buffs().iter().any(|buff| buff.key == "sleep"));
    assert!(!a.flag(Flag::Sleep));
    assert!(a.flag(Flag::Stun));
    assert!(!a.flag(Flag::Invulnerable));
    assert!(b.can_target_with_profile(1, enemy));
    // A sleep does not hold during 噩梦.
    assert!(!b.status(1, enemy, Status::Sleep, 3.));
    assert!(!b.actors()[enemy].flag(Flag::Sleep));
    // It stands still, and a Carlton with room blocks it on its tile.
    let at = b.actors()[enemy].position();
    step(&mut b, 8);
    assert!(nightmare(&b));
    assert_eq!(b.actors()[enemy].position(), at);
    let free = *carltons(&b)
        .iter()
        .find(|&&j| !b.actors().iter().any(|e| e.blocker == Some(j)))
        .expect("the 噩梦 request summons a Carlton");
    let (row, col) = b.actors()[free].tile();
    b.actor_mut(enemy)
        .set_position((f64::from(col), f64::from(row)));
    step(&mut b, 2);
    assert!(nightmare(&b));
    assert_eq!(b.actors()[enemy].blocker, Some(free));
}

// The victim reacts to damage whether or not it has a source.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_sourceless_damage_wakes_a_nightmare() {
    let mut b = field(support::pack(), "chess_char_5_diy1_a", 1);
    step(&mut b, 10);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    step(&mut b, 55);
    let held = |b: &Battle, j: usize| b.actors()[j].buffs().iter().any(|buff| buff.key == "nightmare");
    let enemy = (0..b.actors().len())
        .find(|&j| b.actors()[j].alive && b.actors()[j].is_enemy() && !b.actors()[j].flag(Flag::Stun) && !held(&b, j))
        .unwrap();
    b.status(0, enemy, Status::Sleep, 3.);
    step(&mut b, 2);
    assert!(held(&b, enemy));
    let amount = b.actors()[enemy].max_hp() * 0.5;
    #[derive(Debug, Default)]
    struct WakeHits(usize);
    b.hooks_mut().on_damage_hit.on(0, false, |b, _, d| {
        if d.source == Some(0) && d.kind == DamageType::Arts && d.is_skill && !d.is_attack() {
            assert_eq!(d.attack_type, simcore_engine::engine::AttackType::Normal);
            b.content_mut().get_or_default::<WakeHits>().0 += 1;
        }
    });
    b.deal_damage(enemy, crate::support::sourceless_damage(DamageType::True, amount, None, None));
    assert!(!held(&b, enemy));
    step(&mut b, 30);
    assert!(b.content_mut().get_or_default::<WakeHits>().0 > 0);
}

// The nightmare lives on its victim: it counts the damage taken there, blocks sleep and keeps the ATK for
// its wake-up burst. After 莫菲丝 falls it still refuses sleep and still wakes early with its burst.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nightmare_wakes_without_a_burst_when_morphs_falls() {
    let pack = support::pack();
    let mut b = field(pack, "chess_char_5_diy1_a", 1);
    step(&mut b, 10);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    // Isolate the sleep application before the second skill attack.
    step(&mut b, 32);
    assert_eq!(b.actors()[0].skill_casts(), 1);
    let free = |b: &Battle| {
        b.actors()
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                a.alive
                    && a.is_enemy()
                    && a.blocker.is_none()
                    && !a.flag(Flag::Stun)
                    && !a.buffs().iter().any(|buff| buff.key == "nightmare")
            })
            .map(|(j, _)| j)
            .collect::<Vec<_>>()
    };
    let list = free(&b);
    let (enemy, neighbour) = (list[0], list[1]);
    b.actor_mut(enemy).set_position((4., 10.));
    assert!(b.status(0, enemy, Status::Sleep, 3.));
    step(&mut b, 2);
    let nightmare = |b: &Battle| {
        b.actors()[enemy]
            .buffs()
            .iter()
            .any(|buff| buff.key == "nightmare")
    };
    assert!(nightmare(&b));
    b.knock_out(0);
    step(&mut b, 2);
    assert!(!b.actors()[0].alive);
    assert!(
        !b.status(1, enemy, Status::Sleep, 3.),
        "sleep held during 噩梦 after 莫菲丝 fell"
    );
    b.actor_mut(neighbour).set_position((4.5, 10.));
    let before = b.actors()[neighbour].hp();
    let threshold = 0.4 * b.actors()[enemy].max_hp();
    let mut hit = crate::support::ordinary_damage(Some(1), DamageType::True, threshold + 1.);
    hit.ignore_sleep = true;
    b.deal_damage(enemy, hit);
    assert!(!nightmare(&b), "the 噩梦 did not end at its threshold");
    step(&mut b, 2);
    assert_eq!(b.actors()[neighbour].hp(), before, "the wake burst has no source");
}

#[derive(Debug, Default)]
struct CarltonDeaths(Vec<Option<usize>>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_morphs_s3_transfer_damage_has_no_source() {
    // The damage S3 transfers is sourceless true damage, so its kills are not 莫菲丝's: a Carlton it kills
    // rolls the ordinary spawn chance.
    let pack = support::pack();
    let mut b = field(pack, "chess_char_5_diy1_a", 2);
    step(&mut b, 10);
    let enemy = b
        .actors()
        .iter()
        .position(|a| a.alive && a.is_enemy())
        .unwrap();
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    step(&mut b, 55);
    assert!(b.actors()[0].active);
    let spawned = carltons(&b);
    assert_eq!(spawned.len(), 4);
    b.hooks_mut()
        .on_death_context
        .on(-100, false, |b, j, _, killer, _| {
            if b.actors()[j].key() == TOKEN {
                b.content_mut()
                    .get_or_default::<CarltonDeaths>()
                    .0
                    .push(killer);
            }
        });
    let low = spawned[0];
    b.actor_mut(low).set_current_hp(10.);
    let hit = 1000. + b.actors()[0].defense();
    b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Phys, hit));
    assert!(!b.actors()[low].alive);
    let deaths = &b.content().get::<CarltonDeaths>().unwrap().0;
    assert_eq!(deaths.as_slice(), &[None]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn morphs_crash_stops_when_the_original_caster_leaves() {
    let (mut b, inside, _) = launch_crash();
    b.knock_out(0);
    assert!(b.redeploy_home(0, simcore_engine::engine::RedeployCost::Free));
    for _ in 0..40 {
        step(&mut b, 1);
        assert!(!has_crash(&b, inside));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn morphs_delayed_crash_cannot_switch_casters() {
    let (mut b, inside, _) = launch_crash();
    for _ in 0..40 {
        step(&mut b, 1);
        if has_crash(&b, inside) {
            break;
        }
    }
    assert!(has_crash(&b, inside));
    b.knock_out(0);
    assert!(b.redeploy_home(0, simcore_engine::engine::RedeployCost::Free));
    b.hooks_mut().on_damage_hit.on(-1000, false, |_, _, d| {
        assert!(!d.tags.contains(&"morphs:hazard"), "{d:?}");
    });
    step(&mut b, 24);
}
