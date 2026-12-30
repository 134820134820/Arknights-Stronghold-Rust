use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{
    Battle, Frame, SkillActivation, SpGainOptions, SpSource,
};
use simcore_model::combat::DamageType;

const DT: f64 = Frame::FIELD.seconds;

/// `unit` on (9,3) facing right; `enemies` spawn at 0.1 s on row 9 and barely move.
fn field(
    pack: &simcore::pack::Pack,
    unit: Option<(&str, usize)>,
    enemies: &[&str],
    edit: impl FnOnce(&mut Value),
) -> Battle {
    build_field(pack, unit, enemies, false, edit)
}

/// `leader`: in a leader battle, on its clock, `unit` on (3,8) and the enemies' row 3.
fn build_field(
    pack: &simcore::pack::Pack,
    unit: Option<(&str, usize)>,
    enemies: &[&str],
    leader: bool,
    edit: impl FnOnce(&mut Value),
) -> Battle {
    let mut spec = crate::base_spec();
    if leader {
        spec["kind"] = json!("boss");
        spec["round"] = json!(14);
        spec["boss"] = json!({"poolMax":99_600_000,"poolHp":99_600_000});
        spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
        spec["stageId"] = json!("act3autochess_m01");
    }
    let (row, col) = if leader { (3, 8) } else { (9, 3) };
    if let Some((chess, skill)) = unit {
        spec["players"][0]["units"] = json!([{
            "uid": 1, "kind": "chess", "chessId": chess, "row": row, "col": col, "dir": "RIGHT",
            "items": [], "skillIndex": skill, "potential": 6
        }]);
        if chess.starts_with("char_") {
            let pick = &mut spec["players"][0]["units"][0];
            pick["chessId"] = json!("chess_char_6_diy1_a");
            pick["diy"] = json!({"charId":chess, "skillIndex":skill});
        }
    }
    spec["routes"][0]["start"] = json!([row, col + 6]);
    spec["routes"][0]["end"] = json!([row, col - 1]);
    spec["spawns"] = json!(
        enemies
            .iter()
            .map(|key| json!({"time": 0.1, "enemyKey": key, "count": 1, "interval": 0.1, "routeIndex": 0}))
            .collect::<Vec<_>>()
    );
    let mut overrides = json!({});
    for key in enemies {
        overrides[*key] = json!({"stats": {"maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001}});
    }
    spec["enemyOverrides"] = overrides;
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    edit(&mut data);
    support::build(&spec, &data).unwrap()
}

fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

fn spawned(b: &mut Battle, n: usize) -> Vec<usize> {
    for _ in 0..90 {
        let list: Vec<_> = (0..b.actors().len())
            .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
            .collect();
        if list.len() >= n {
            return list;
        }
        step(b, 1);
    }
    panic!("enemies did not spawn");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_apoptosis_starts_one_tick_after_burst_then_pulses_fifteen_times() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_4_07_a", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    let hp = b.actors()[j].hp();
    // Trigger before the buff pass, so even an early burst must wait for the next frame.
    b.after_effect(0., false, move |b| {
        let mut d = crate::support::ordinary_damage(Some(0), DamageType::Element, 2000.);
        d.element = Some("apoptosis");
        b.deal_damage(j, d);
    });
    for frame in 0..=451 {
        step(&mut b, 1);
        let ticks = ((frame + 29) / 30).min(15);
        assert_eq!(
            hp - b.actors()[j].hp(),
            800. * ticks as f64,
            "frame {frame}"
        );
    }
}

/// 凋亡 on an operator: 100 arts damage and 1 SP on the frame after the burst, then every second, fifteen in all.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn operator_apoptosis_starts_one_tick_after_burst_then_pulses_fifteen_times() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_4_07_a", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.gain_skill_points(0, 20., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(!b.actors()[0].active);
    let sp = b.actors()[0].skill_points();
    assert!(sp > 15.);
    #[derive(Debug, Default)]
    struct Pulses(Vec<f64>);
    b.hooks_mut().on_damage_landing.on(0, false, |b, i, d, _| {
        if i == 0 && d.tags.contains(&"apoptosis") {
            let sp = b.actors()[0].skill_points();
            b.content_mut().get_or_default::<Pulses>().0.push(sp);
        }
    });
    b.after_effect(0., false, move |b| {
        let mut d = crate::support::ordinary_damage(Some(j), DamageType::Element, 2000.);
        d.element = Some("apoptosis");
        b.deal_damage(0, d);
    });
    for frame in 0_usize..=448 {
        step(&mut b, 1);
        let ticks = frame.div_ceil(30).min(15);
        let pulses = b.content().get::<Pulses>().map_or(vec![], |p| p.0.clone());
        assert_eq!(pulses.len(), ticks, "frame {frame}");
        assert!((b.actors()[0].skill_points() - (sp - ticks as f64)).abs() < 1e-6, "frame {frame}");
    }
}

fn cast(b: &mut Battle) {
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn timed_skill_recovers_naturally_only_after_expiry_frame() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_4_07_a", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    spawned(&mut b, 1);
    cast(&mut b);
    let duration = (b.actors()[0].skill_definition().unwrap().duration / DT).round() as usize;
    assert_eq!(duration, 600);
    crate::spell_field::probe_sp_unlock(&mut b);
    step(&mut b, duration - 1);
    assert!(b.actors()[0].active);
    let start = b.actors()[0].skill_points();
    step(&mut b, 1);
    assert!(!b.actors()[0].active);
    assert_eq!(b.actors()[0].skill_points(), start);
    step(&mut b, 1);
    assert!(b.actors()[0].skill_points() > start);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reaper_heals_keep_the_first_ticks_remainder() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_3_04_a", 0)),
        &["enemy_1007_slime"; 5],
        |_| {},
    );
    let targets = spawned(&mut b, 5);
    b.actor_mut(0).put(simcore_engine::engine::Buff::new("test:block", json!({"blockCnt": 4})));
    b.actor_mut(0).set_current_hp(500.);
    assert!(b.force_attack(0, Some(&targets), true));
    let mut hp = 500.;
    let mut heals = vec![];
    for frame in 1..=16 {
        step(&mut b, 1);
        let now = b.actors()[0].hp();
        if now > hp {
            heals.push(frame);
        }
        hp = now;
    }
    assert_eq!(heals, [1, 4, 8, 11, 15]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_s2_teleports_four_ticks_after_damage() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_4_07_a", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((4., 9.));
    let hp = b.actors()[j].hp();
    cast(&mut b);
    let mut damage = None;
    for frame in 1..=30 {
        step(&mut b, 1);
        if b.actors()[j].hp() < hp {
            damage.get_or_insert(frame);
        }
        if b.actors()[j].tile() == (9, 3) {
            assert_eq!(damage, Some(17));
            assert_eq!(frame, 21);
            return;
        }
    }
    panic!("no teleport");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn normal_attacks_wait_out_the_cooldown_and_a_frame_on_both_sides() {
    let pack = support::pack();
    for (seconds, unit, enemy) in [
        (1.074, 32, 34),
        (0.915, 27, 29),
        (1.05, 32, 33),
        (0.678, 20, 20),
        (2.85, 86, 87),
    ] {
        let mut b = field(
            pack,
            Some(("chess_char_4_07_a", 1)),
            &["enemy_1007_slime"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        b.actor_mut(j).put(simcore_engine::engine::Buff::new(
            "test:armed",
            json!({"atkFlat": 10.}),
        ));
        assert!(b.actors()[j].attack() > 0.);
        b.actor_mut(j).set_position((3.2, 9.));
        b.set_skill_trigger(0, simcore_model::combat::SkillTrigger::Never, None);
        for i in [0, j] {
            b.actor_mut(i).replace_base_attack_interval(seconds);
        }
        let mut attacks = [vec![], vec![]];
        for frame in 0..360 {
            let before = [0, j].map(|i| b.actors()[i].last_attack_time());
            step(&mut b, 1);
            for (side, i) in [0, j].into_iter().enumerate() {
                if b.actors()[i].last_attack_time() > before[side] {
                    attacks[side].push(frame);
                }
            }
        }
        for (side, hits) in attacks.iter().enumerate() {
            assert!(
                hits.len() >= 3 && hits.windows(2).all(|p| p[1] - p[0] == [unit, enemy][side]),
                "{seconds} side {side}: {hits:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn full_seconds_gain_the_frame_the_next_attack_is_seen_on() {
    let pack = support::pack();
    for (seconds, frames) in [(1., 32), (3., 91)] {
        let mut b = field(
            pack,
            Some(("char_300_phenxi", 2)),
            &["enemy_9035_acspider"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        b.actor_mut(j).set_position((5., 9.));
        b.actor_mut(j).replace_base_attack_interval(seconds);
        let mut hits = vec![];
        for frame in 0..340 {
            let before = b.actors()[j].last_attack_time();
            step(&mut b, 1);
            if b.actors()[j].last_attack_time() > before {
                hits.push(frame);
            }
        }
        assert!(
            hits.len() >= 3 && hits.windows(2).all(|p| p[1] - p[0] == frames),
            "{seconds}: {hits:?}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_attack_cooldown_is_the_exact_interval() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_4_07_a", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let enemy = spawned(&mut b, 1)[0];
    for i in [0, enemy] {
        let a = b.actor_mut(i);
        for seconds in [1.074, 0.915, 1.05, 0.678] {
            a.replace_base_attack_interval(seconds);
            a.start_attack_interval();
            assert!((a.interval() - seconds).abs() < 1e-9, "{}", a.interval());
            assert!((a.attack_cooldown() - seconds).abs() < 1e-9);
        }
    }
}

fn track_hits(b: &mut Battle, tag: &'static str) -> std::rc::Rc<std::cell::RefCell<Vec<i32>>> {
    let frames = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = frames.clone();
    let start = b.time();
    b.hooks_mut()
        .on_damage_hit
        .on(1000, false, move |b, _, hit| {
            if hit.tags.contains(&tag) {
                log.borrow_mut()
                    .push(((b.time() - start) / b.dt()).round() as i32);
            }
        });
    frames
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leizi_currents_are_staggered_after_the_hit() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("char_1043_leizi2", 2)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((4., 9.));
    let hits = track_hits(&mut b, "leizi2:current");
    cast(&mut b);
    // 15 landing steps + 13 to the melee event, then one to the first current.
    step(&mut b, 63);
    let hits = hits.borrow();
    assert!(hits.len() >= 4, "{hits:?}");
    assert_eq!(&hits[..4], &[29, 37, 45, 53]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leizi_first_current_moves_up_and_rehits_after_nineteen_frames() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("char_1043_leizi2", 2)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((4., 9.));
    let hits = track_hits(&mut b, "leizi2:current");
    cast(&mut b);
    step(&mut b, 30);
    assert_eq!(&*hits.borrow(), &[29]);
    // Follow the first current one tile UP. The remaining three paths miss.
    b.actor_mut(j).set_position((4., 10.));
    step(&mut b, 39);
    assert_eq!(&*hits.borrow(), &[29, 48, 67]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_fireballs_spawn_on_six_explode_on_seven_and_repeat_after_47_ticks() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("char_1020_reed2", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    // At the carrier center all three stay in contact for the full test.
    // A target one tile away moves in and out of each ball's path.
    let center = b.actors()[0].position();
    b.actor_mut(j).set_position(center);
    // Held on the very centre it stays there; a step off it, it would be pushed out to half a tile.
    b.search_blockees(0);
    let hits = track_hits(&mut b, "fireball");
    cast(&mut b);
    // The engine increments its clock at the end of the step.
    for frame in 0..=6 {
        step(&mut b, 1);
        let spawned = b.actors()[0]
            .buffs()
            .iter()
            .any(|x| x.key.starts_with("reed2:fireball:"));
        assert_eq!(spawned, frame == 6, "fireball on frame {frame}");
        assert!(hits.borrow().is_empty());
    }
    step(&mut b, 101);
    assert_eq!(&*hits.borrow(), &[7, 7, 7, 54, 54, 54, 101, 101, 101]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angel_s2_self_barrier_is_two_ticks_after_ally() {
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid":1,"kind":"chess","chessId":"chess_char_6_diy1_a","diy":{"charId":"char_1041_angel2","skillIndex":1},"skillIndex":1,"potential":6,"row":9,"col":3,"dir":"RIGHT","items":[]},
        {"uid":2,"kind":"chess","chessId":"chess_char_4_07_a","skillIndex":1,"row":9,"col":4,"dir":"RIGHT","items":[]}
    ]);
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 1);
    cast(&mut b);
    for f in 1..=19 {
        step(&mut b, 1);
        for (i, first) in [(0, 19), (1, 17)] {
            assert_eq!(
                b.actors()[i]
                    .buffs()
                    .iter()
                    .any(|x| x.key.starts_with("angel2:barrier")),
                f >= first,
                "{i} at {f}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_vortex_starts_40_frames_after_stopping_then_every_30() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_6_04_a", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((6., 9.));
    let hits = track_hits(&mut b, "clemnt:vortex");
    cast(&mut b);
    let mut carried = false;
    let mut stopped = None;
    for frame in 0..180 {
        step(&mut b, 1);
        if b.actors()[j]
            .buffs()
            .iter()
            .any(|x| x.key.starts_with("clemnt:carry:"))
        {
            carried = true;
        } else if carried {
            stopped.get_or_insert(frame);
        }
    }
    let stopped = stopped.expect("passenger released when the cabin stops");
    assert_eq!(
        &hits.borrow()[..3],
        &[stopped + 40, stopped + 70, stopped + 100]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_salvo_waits_a_full_period_before_each_impact() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_6_04_a", 2)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((5., 9.));
    cast(&mut b);
    step(&mut b, 10);
    assert!(b.actors()[0].active);
    let hits = track_hits(&mut b, "clemnt:bomb");
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Element, 2000.);
    hit.element = Some("erosion");
    b.deal_damage(j, hit);
    // Launch at tick 0. The first impact is on tick 31.
    step(&mut b, 31);
    assert!(hits.borrow().is_empty());
    step(&mut b, 65);
    hits.borrow_mut().dedup();
    assert_eq!(&*hits.borrow(), &[31, 62, 93]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lemuen_fast_kills_still_wait_for_reaim() {
    let pack = support::pack();
    // A third slime outside range keeps the clock running after the last shot.
    let mut b = field(
        pack,
        Some(("chess_char_6_18_a", 1)),
        &["enemy_1007_slime"; 3],
        |data| {
            data["wave"]["enemy_1007_slime"]["rank"] = json!("ELITE");
        },
    );
    let mut js = spawned(&mut b, 3);
    js.truncate(2);
    for &j in &js {
        b.actor_mut(j).set_position((5., 9.));
    }
    step(&mut b, 210);
    for &j in &js {
        assert!(
            b.actors()[j]
                .buffs()
                .iter()
                .any(|x| x.key == "lemuen:wanted")
        );
        b.actor_mut(j).set_enemy_hp(1.);
    }
    let hits = track_hits(&mut b, "snipe");
    cast(&mut b);
    let spare = b.actors()[0].skill_rounds() - 2;
    b.spend_skill_ammo(0, spare, None);
    let ammo = b.actors()[0].skill_rounds();
    for frame in 0..=37 {
        step(&mut b, 1);
        assert_eq!(
            b.actors()[0].skill_rounds(),
            ammo - usize::from(frame >= 2) - usize::from(frame >= 37),
            "frame {frame}"
        );
    }
    assert_eq!(&*hits.borrow(), &[2, 37]);
    assert!(!b.actors()[0].active);
    assert!(
        !b.actors()[0]
            .buffs()
            .iter()
            .any(|x| x.key == "lemuen:recover")
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lemuen_does_not_spend_a_round_while_still_aiming() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_6_18_a", 1)),
        &["enemy_1007_slime"],
        |data| {
            data["wave"]["enemy_1007_slime"]["rank"] = json!("ELITE");
        },
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((5., 9.));
    step(&mut b, 210);
    assert!(
        b.actors()[j]
            .buffs()
            .iter()
            .any(|x| x.key == "lemuen:wanted")
    );
    cast(&mut b);
    let rounds = b.actors()[0].skill_rounds();
    step(&mut b, 5);
    assert!(b.actors()[0].buffs().iter().any(|x| x.key == "lemuen:aim"));
    assert_eq!(b.actors()[0].skill_rounds(), rounds);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpia_anchor_hits_and_moves_only_on_arrival() {
    let pack = support::pack();
    for distance in [2, 5] {
        let mut b = field(
            pack,
            Some(("chess_char_5_10_a", 2)),
            &["enemy_1007_slime"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        b.actor_mut(j).set_position(((3 + distance) as f64, 9.));
        step(&mut b, 2);
        let hp = b.actors()[j].hp();
        cast(&mut b);
        for frame in 0..=10 {
            for flag in [
                simcore_engine::engine::Flag::Invulnerable,
                simcore_engine::engine::Flag::NoBlock,
            ] {
                assert_eq!(b.actors()[0].flag(flag), frame < 10, "guard at {frame}");
            }
            step(&mut b, 1);
        }
        step(&mut b, 17 + 2 * distance - 11);
        assert_eq!(b.actors()[0].tile(), (9, 3));
        assert_eq!(b.actors()[j].hp(), hp);
        step(&mut b, 1);
        assert!(b.actors()[j].hp() < hp, "distance {distance}");
        assert_eq!(b.actors()[0].tile(), (9, 3 + distance as i32));
        // Duration is counted from activation, including wind-up and travel.
        let frames = (b.actors()[0].skill_definition().unwrap().duration / DT).round() as usize;
        assert_eq!(frames, 750);
        step(&mut b, frames - (17 + 2 * distance + 1) - 1);
        assert!(b.actors()[0].active);
        step(&mut b, 1);
        assert!(
            !b.actors()[0].active,
            "distance {distance}, left {}",
            b.actors()[0].time_left()
        );
        // Standing down after S3 is a separate action.
        let marker = b
            .actors()
            .iter()
            .position(|a| a.alive && a.summon_owner() == Some(0) && a.tile() == (9, 3))
            .expect("the anchor marks the original tile");
        for n in 0..10 {
            assert!(b.actors()[marker].alive);
            let a = &b.actors()[0];
            assert_eq!(a.tile(), (9, 3 + distance as i32), "return +{n}");
            assert!(a.flag(simcore_engine::engine::Flag::Invulnerable));
            assert!(a.flag(simcore_engine::engine::Flag::NoBlock));
            assert_eq!(a.skill_points(), 0.);
            step(&mut b, 1);
        }
        // Back home she plays her entrance again, blocking.
        assert_eq!(b.actors()[0].tile(), (9, 3));
        assert!(b.actors()[0].is_entering());
        assert!(!b.actors()[0].flag(simcore_engine::engine::Flag::NoBlock));
        assert!(!b.actors()[marker].alive);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_move_leaves_the_infection_and_the_statuses_behind() {
    let pack = support::pack();
    for infected in [vec![(9, 3)], vec![(9, 3), (9, 5)]] {
        let mut spec = crate::base_spec();
        spec["players"][0]["units"] = json!([{
            "uid": 1, "kind": "chess", "chessId": "chess_char_5_10_a", "row": 9, "col": 3, "dir": "RIGHT",
            "items": [], "skillIndex": 2, "potential": 6
        }]);
        spec["spawns"] = json!([{"time": 0, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        let width = data["tileTerrain"].as_array().unwrap().len() / 19;
        for &(row, col) in &infected {
            data["tileTerrain"][row * width + col] = json!("infection");
        }
        let mut b = support::build(&spec, &data).unwrap();
        step(&mut b, 3);
        let has = |b: &Battle, key: &str| b.actors()[0].buffs().iter().any(|x| x.key == key);
        assert!(has(&b, "terrain:infection"));
        assert!(b.status(1, 0, simcore_model::combat::Status::Stun, 9.));
        assert!(b.move_redeploy(0, (9, 5), false));
        assert!(!has(&b, "stun"));
        assert_eq!(has(&b, "terrain:infection"), infected.len() == 2);
        step(&mut b, 30);
        assert_eq!(has(&b, "terrain:infection"), infected.len() == 2);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpia_return_does_not_move_a_new_deployment() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_5_10_a", 2)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((5., 9.));
    step(&mut b, 2);
    cast(&mut b);
    step(&mut b, 30);
    b.end_skill(0);
    assert_eq!(b.actors()[0].tile(), (9, 5));
    b.retreat(
        0,
        simcore_engine::engine::DeathReason::Retreat,
        false,
        false,
    );
    assert!(b.redeploy_operator(0, Some((9, 4)), None));
    step(&mut b, 12);
    assert_eq!(b.actors()[0].tile(), (9, 4));
    assert!(!b.actors()[0].flag(simcore_engine::engine::Flag::NoBlock));
    assert!(
        !b.actors()
            .iter()
            .any(|a| a.alive && a.summon_owner() == Some(0))
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpia_cancelled_throw_never_lands() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("chess_char_5_10_a", 2)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    let hp = b.actors()[j].hp();
    cast(&mut b);
    step(&mut b, 5);
    b.end_skill(0);
    step(&mut b, 35);
    assert_eq!(b.actors()[0].tile(), (9, 3));
    assert_eq!(b.actors()[j].hp(), hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_s2_uses_the_skill_clip_and_finishes_the_last_attack_cycle() {
    let pack = support::pack();
    // Compare unbuffed playback with two attack speed bonuses.
    for (bonus, period, windup) in [(0, 86, 16), (50, 57, 11), (100, 43, 8)] {
        let mut b = field(
            pack,
            Some(("char_1052_kalts2", 1)),
            &["enemy_1007_slime"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        b.actor_mut(j).set_position((4., 9.));
        b.actor_mut(0).put(simcore_engine::engine::Buff::new(
            "test:aspd",
            json!({"aspd":bonus}),
        ));
        cast(&mut b);
        let mut shots = vec![];
        let mut rounds = 0;
        let end = 22 + 10 * period + 1;
        for frame in 1..=end {
            step(&mut b, 1);
            let a = &b.actors()[0];
            if a.skill_rounds() < rounds {
                shots.push(frame);
            }
            rounds = a.skill_rounds();
            if frame >= 22 {
                assert_eq!(
                    a.active,
                    frame < end,
                    "bonus {bonus}, frame {frame}, {shots:?}"
                );
            }
        }
        assert_eq!(
            shots,
            (0..10)
                .map(|n| 22 + windup + n * period)
                .collect::<Vec<_>>()
        );
        crate::spell_field::probe_sp_unlock(&mut b);
        assert_eq!(b.actors()[0].skill_points(), 0.);
        step(&mut b, 1);
        assert!(b.actors()[0].skill_points() > 0.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_s2_last_shot_holds_sp_until_the_tail_ends() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("char_1052_kalts2", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((4., 9.));
    cast(&mut b);
    step(&mut b, 21);
    assert_eq!(b.actors()[0].skill_rounds(), 10);
    b.spend_skill_ammo(0, 9, None);
    crate::spell_field::probe_sp_unlock(&mut b);
    assert!(b.force_attack(0, Some(&[j]), false));
    assert_eq!(b.actors()[0].skill_rounds(), 0);
    step(&mut b, 70);
    assert!(b.actors()[0].active);
    step(&mut b, 1);
    assert!(!b.actors()[0].active);
    assert_eq!(b.actors()[0].skill_points(), 0.);
    step(&mut b, 1);
    assert!(b.actors()[0].skill_points() > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_replenishment_cancels_tail_and_forced_shots_do_not_restart_it() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("char_1052_kalts2", 1)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    cast(&mut b);
    step(&mut b, 21);
    b.spend_skill_ammo(0, 9, None);
    assert!(b.force_attack(0, Some(&[j]), false));
    step(&mut b, 20);
    let left = b.actors()[0].time_left();
    assert!(b.force_attack(0, Some(&[j]), true));
    assert_eq!(b.actors()[0].time_left(), left);
    b.actor_mut(0).add_ammo(1);
    assert!(b.actors()[0].time_left().is_infinite());
    assert_eq!(b.actors()[0].skill_rounds(), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_secondary_effect_follows_primary_by_thirteen_frames() {
    let pack = support::pack();
    for enemy_first in [true, false] {
        let mut b = field(
            pack,
            Some(("char_1052_kalts2", 1)),
            &["enemy_1007_slime"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        cast(&mut b);
        step(&mut b, 21);
        b.actor_mut(j).set_position((3.2, 9.));
        b.actor_mut(0).set_current_hp(500.);
        let hp = b.actors()[j].hp();
        let mut hurt = None;
        let mut heal = None;
        b.after_effect(0., false, move |b| {
            assert!(b.force_attack(0, Some(&[if enemy_first { j } else { 0 }]), false));
        });
        for f in 0..40 {
            step(&mut b, 1);
            if b.actors()[0].hp() > 500. {
                heal.get_or_insert(f);
            }
            if b.actors()[j].hp() < hp {
                hurt.get_or_insert(f);
            }
        }
        assert_eq!(
            heal.unwrap() - hurt.unwrap(),
            if enemy_first { 13 } else { -13 }
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_secondary_effect_cannot_outlive_its_deployment() {
    use simcore_engine::engine::DeathReason;
    let pack = support::pack();
    for (enemy_first, redeploy) in [(false, false), (false, true), (true, true)] {
        let mut b = field(
            pack,
            Some(("char_1052_kalts2", 1)),
            &["enemy_1007_slime"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        cast(&mut b);
        step(&mut b, 21);
        b.actor_mut(j).set_position((3.2, 9.));
        b.actor_mut(0).set_current_hp(500.);
        let hp = b.actors()[j].hp();
        b.after_effect(0., false, move |b| {
            assert!(b.force_attack(0, Some(&[if enemy_first { j } else { 0 }]), false));
        });
        let primary = (0..30).any(|_| {
            step(&mut b, 1);
            if enemy_first {
                b.actors()[j].hp() < hp
            } else {
                b.actors()[0].hp() > 500.
            }
        });
        assert!(primary);
        let deployment = b.actors()[0].deployment();
        b.retreat(0, DeathReason::Retreat, false, false);
        assert!(!b.actors()[0].alive);
        if redeploy {
            assert!(b.redeploy_operator(0, None, None));
            assert_ne!(b.actors()[0].deployment(), deployment);
            b.actor_mut(0).set_current_hp(500.);
        }
        let now = b.time();
        step(&mut b, 14);
        assert!(b.time() - now >= 13. * DT);
        if enemy_first {
            assert_eq!(b.actors()[0].hp(), 500.);
        } else {
            assert_eq!(b.actors()[j].hp(), hp);
        }
    }
}

// Pick a fractional interval that rounds down, even with a kit's own ASPD modifiers.
fn set_short_period(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    a.replace_base_attack_interval(1.);
    let base = 0.678 / a.interval();
    a.replace_base_attack_interval(base);
    assert!((a.interval() - 0.678).abs() < 1e-9, "{}", a.interval());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn detached_drone_uses_the_frame_aligned_period() {
    let pack = support::pack();
    let mut b = field(
        pack,
        Some(("char_377_gdglow", 2)),
        &["enemy_1007_slime"],
        |_| {},
    );
    let j = spawned(&mut b, 1)[0];
    b.actor_mut(j).set_position((4., 9.));
    cast(&mut b);
    step(&mut b, 30);
    set_short_period(&mut b, 0);
    let hits = track_hits(&mut b, "gdglow:drone");
    step(&mut b, 105);
    hits.borrow_mut().dedup();
    let hits = hits.borrow();
    assert!(
        hits.len() >= 3 && hits.windows(2).all(|p| p[1] - p[0] == 20),
        "{hits:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn special_attacks_use_the_frame_aligned_period() {
    let pack = support::pack();
    for leader in [false, true] {
        let key = if leader {
            "enemy_9035_acspider"
        } else {
            "enemy_1007_slime"
        };
        let mut b = field(pack, Some(("char_300_phenxi", 2)), &[key], |_| {});
        let j = spawned(&mut b, 1)[0];
        b.actor_mut(j).set_position((5., 9.));
        let i = if leader {
            j
        } else {
            cast(&mut b);
            0
        };
        step(&mut b, 30);
        set_short_period(&mut b, i);
        let mut hits = vec![];
        for frame in 0..180 {
            let before = b.actors()[i].attack_count();
            step(&mut b, 1);
            if b.actors()[i].attack_count() > before {
                hits.push(frame);
            }
        }
        assert!(
            hits.len() >= 3 && hits.windows(2).all(|p| p[1] - p[0] == 22),
            "{key}: {hits:?}"
        );
    }
}

// Route warnings are scheduled three seconds before a spawn. Record the real arrivals, including another
// route and a repeated enemy in the same queue.
fn opening_arrivals(wave: &str, round: i32, mut first: Value) -> Vec<u32> {
    first["count"] = json!(2);
    first["interval"] = json!(8);
    three_arrivals(
        wave,
        round,
        json!([
            {"time":5,"enemyKey":"enemy_1116_liprr","routeIndex":2,"count":1},
            first
        ]),
    )
}

fn three_arrivals(wave: &str, round: i32, spawns: Value) -> Vec<u32> {
    let mut spec = crate::base_spec();
    spec["waveId"] = json!(wave);
    spec["round"] = json!(round);
    spec["flags"] = support::season()
        .modes
        .get("mode_single_20")
        .unwrap()
        .fight_flags(round, simcore_engine::engine::Frame::FIELD);
    spec["players"][0]["units"] = json!([{
        "uid":1, "kind":"chess", "chessId":"chess_char_1_01_a", "row":9, "col":3,
        "dir":"RIGHT", "items":[], "skillIndex":1, "potential":1
    }]);
    spec["routes"] = json!(vec![spec["routes"][0].clone(); 16]);
    spec["spawns"] = spawns;
    let mut b = support::build(&spec, &crate::resolve(&spec)).unwrap();
    let mut arrivals = vec![];
    for _ in 0..450 {
        step(&mut b, 1);
        if b.tick == 30 {
            // Branch gains SP while the cost counter is still locked.
            assert!((b.actors()[0].skill_points() - 1.).abs() < 1e-6);
        }
        while arrivals.len() < b.actors().iter().filter(|a| a.is_enemy()).count() {
            arrivals.push(b.tick);
        }
        if arrivals.len() == 3 {
            break;
        }
    }
    arrivals
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spawn_predelays_add_one_float_interval_per_enemy() {
    let arrivals = three_arrivals("act3autochess_h01", 8, json!([{
        "time":4, "count":3, "interval":0.05, "enemyKey":"enemy_1116_liprr",
        "routeIndex":0, "actionIndex":0
    }]));
    assert_eq!(arrivals, [221, 224, 227]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn early_route_preview_delays_the_whole_spawn_queue() {
    for (wave, round, route) in [
        ("act3autochess_07", 7, 5),
        ("act3autochess_07", 7, 13),
        ("act3autochess_06", 6, 4),
        ("act3autochess_06", 6, 6),
        ("act3autochess_h02", 9, 0),
    ] {
        let first = 167 + round as u32 * 3;
        assert_eq!(
            opening_arrivals(
                wave,
                round,
                json!({
                    "time":2,"enemyKey":"enemy_1116_liprr","routeIndex":route,"actionIndex":route
                })
            ),
            [first + 2, first + 93, first + 244],
            "{wave} route {route}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_second_spawn_without_a_route_preview_keeps_its_time() {
    let row = json!({"time":2,"enemyKey":"enemy_1116_liprr","routeIndex":0,"actionIndex":0});
    assert_eq!(
        opening_arrivals("act3autochess_h01", 8, row),
        [161, 252, 403]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn birth_delay_advances_the_preview_and_shifts_other_actions() {
    for (wave, round, action, time, other) in [
        ("act3autochess_04", 4, 3, 3, 269),
        ("act3autochess_06", 6, 4, 2, 305),
    ] {
        let row = json!({"time":time,"enemyKey":"enemy_10043_sailor",
            "routeIndex":action,"actionIndex":action});
        let first = 167 + round as u32 * 3;
        assert_eq!(
            opening_arrivals(wave, round, row),
            [first + 2, other + 3, first + 244],
            "{wave}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn birth_starts_early_even_without_a_route_preview() {
    let row = json!({"time":2,"enemyKey":"enemy_10043_sailor","routeIndex":0,"actionIndex":0});
    assert_eq!(
        opening_arrivals("act3autochess_h01", 8, row),
        [131, 252, 373]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bounty_alone_in_an_invalid_slot_inherits_its_preview() {
    // No ordinary enemy for h02 action 0. The bounty keeps the preview on either route.
    for route in [1, 0] {
        let rows = json!([
            {"time":3,"enemyKey":"enemy_1005_yokai_2","routeIndex":9,"actionIndex":9},
            {"time":3,"enemyKey":"enemy_1005_yokai_2","routeIndex":15,"actionIndex":15},
            {"time":2,"enemyKey":"enemy_1007_slime","tag":"bounty","routeIndex":route,"actionIndex":0}
        ]);
        // Three pairs of previews precede the bounty. The two flyers share an offset.
        assert_eq!(
            three_arrivals("act3autochess_h02", 9, rows),
            [200, 231, 232]
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_action_previews_its_first_own_enemy_and_its_first_bounty() {
    // The own enemy walks in at 2.5 s, one second of entrance before its time: its previews are due at -0.5 and
    // -0.2. The bounty's follow at 0 and 0.3.
    let rows = json!([
        {"time":3.5,"enemyKey":"enemy_10043_sailor","routeIndex":3,"actionIndex":3},
        {"time":5,"enemyKey":"enemy_1116_liprr","routeIndex":2,"actionIndex":2},
        {"time":3,"enemyKey":"enemy_1007_slime","tag":"bounty","routeIndex":3,"actionIndex":3}
    ]);
    assert_eq!(three_arrivals("act3autochess_04", 4, rows), [183, 199, 260]);
}

/// Waits given in seconds, and one given in frames, on the 0.05 s frame of a leader battle.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn projectile_waits_follow_the_leader_battle_clock() {
    let pack = support::pack();
    let start = |chess, skill, x| {
        let mut b = build_field(pack, Some((chess, skill)), &["enemy_1007_slime"], true, |_| {});
        assert_eq!(b.dt(), 0.05);
        let j = spawned(&mut b, 1)[0];
        b.actor_mut(j).set_position((x, 3.));
        (b, j)
    };
    let open = |b: &mut Battle| {
        b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        for _ in 0..60 {
            if b.actors()[0].skill_casts() > 0 || b.activate_ready_skill(0, SkillActivation::StoredCharge) {
                return;
            }
            step(b, 1);
        }
        panic!("the skill never opened");
    };
    let gaps = |hits: &[i32]| hits.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();

    // 克莱门莎 S3: a second and a frame each.
    let (mut b, j) = start("chess_char_6_04_a", 2, 10.);
    open(&mut b);
    step(&mut b, 10);
    let hits = track_hits(&mut b, "clemnt:bomb");
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Element, 2000.);
    hit.element = Some("erosion");
    b.deal_damage(j, hit);
    step(&mut b, 70);
    hits.borrow_mut().dedup();
    assert_eq!(&*hits.borrow(), &[21, 42, 63]);

    // 克莱门莎 S2: ten frames, then a second each.
    let (mut b, j) = start("chess_char_6_04_a", 1, 11.);
    let hits = track_hits(&mut b, "clemnt:vortex");
    open(&mut b);
    let (mut carried, mut stopped) = (false, None);
    for frame in 0..140 {
        step(&mut b, 1);
        let on = b.actors()[j].buffs().iter().any(|x| x.key.starts_with("clemnt:carry:"));
        if carried && !on {
            stopped.get_or_insert(frame);
        }
        carried |= on;
    }
    let stopped = stopped.unwrap();
    assert_eq!(&hits.borrow()[..3], &[stopped + 30, stopped + 50, stopped + 70]);

    // 雷子 S3: 0.28 s between the four currents, 0.6 s before one hits again.
    let (mut b, _) = start("char_1043_leizi2", 2, 9.);
    let hits = track_hits(&mut b, "leizi2:current");
    open(&mut b);
    step(&mut b, 50);
    assert_eq!(gaps(&hits.borrow()[..4]), [6, 6, 6]);
    let (mut b, j) = start("char_1043_leizi2", 2, 9.);
    let hits = track_hits(&mut b, "leizi2:current");
    open(&mut b);
    while hits.borrow().is_empty() {
        step(&mut b, 1);
    }
    b.actor_mut(j).set_position((9., 4.));
    step(&mut b, 27);
    assert_eq!(gaps(&hits.borrow()), [13, 13]);

    // 余 S2: 0.13 s.
    let (mut b, j) = start("chess_char_4_07_a", 1, 9.);
    let hp = b.actors()[j].hp();
    open(&mut b);
    let mut damage = None;
    let teleported = (1..=30).find(|&frame| {
        step(&mut b, 1);
        if b.actors()[j].hp() < hp {
            damage.get_or_insert(frame);
        }
        b.actors()[j].tile() == (3, 8)
    });
    assert_eq!(teleported.unwrap() - damage.unwrap(), 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_followup_reads_attack_at_impact() {
    let pack = support::pack();
    let measure = |gain: f64| {
        let mut b = field(
            pack,
            Some(("char_1052_kalts2", 1)),
            &["enemy_1007_slime"],
            |_| {},
        );
        let j = spawned(&mut b, 1)[0];
        cast(&mut b);
        step(&mut b, 21);
        b.actor_mut(j).set_position((3.2, 9.));
        b.actor_mut(0).set_current_hp(500.);
        let hp = b.actors()[j].hp();
        b.after_effect(0., false, move |b| {
            assert!(b.force_attack(0, Some(&[0]), false));
        });
        let primary = (0..30).any(|_| {
            step(&mut b, 1);
            b.actors()[0].hp() > 500.
        });
        assert!(primary);
        b.actor_mut(0).put(simcore_engine::engine::Buff::new("test:gain", serde_json::json!({"atkPct":gain})));
        step(&mut b, 14);
        hp - b.actors()[j].hp()
    };
    let base = measure(0.);
    assert!(base > 0.);
    let boosted = measure(0.5);
    assert!(boosted > base * 1.1, "{boosted} vs {base}");
}
