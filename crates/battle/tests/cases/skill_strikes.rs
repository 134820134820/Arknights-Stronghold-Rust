use crate::operator_field::{cast, field, losses, setup};
use crate::support;
use simcore_engine::engine::{Battle, Flag, SkillActivation, SpGainOptions, SpSource};
use simcore_engine::unit_content::DamageType;

#[derive(Debug, Default)]
struct Launches(Vec<f64>);

fn watch_skill_shots(b: &mut Battle) {
    b.hooks_mut()
        .on_attack
        .on(0, false, |b, i, _, is_skill, _| {
            if i == 0 && is_skill {
                let now = b.time();
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Launches>()
                    .0
                    .push(now);
            }
        });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_glides_during_the_chant_then_attacks_for_the_whole_skill() {
    let mut b = field("char_1015_aglna2", 1, 1);
    let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    watch_skill_shots(&mut b);
    let start = b.time();
    let mut lift = None;
    let mut open = None;
    let mut protected = false;
    cast(&mut b);
    for f in 1..=760 {
        support::step(&mut b).unwrap();
        if b.actors()[target].is_flying() {
            lift.get_or_insert(f);
        }
        let a = &b.actors()[0];
        if a.active {
            open.get_or_insert(f);
        } else if f == 20 {
            protected = a.flag(Flag::Invulnerable);
        }
    }
    // Compare launch cadence. A moving target can change the flight by a frame.
    let shots: Vec<_> = b.actors()[0]
        .content()
        .get::<Launches>()
        .unwrap()
        .0
        .iter()
        .map(|t| ((t - start) / simcore_engine::engine::Frame::FIELD.seconds).round() as i32 + 1)
        .collect();
    eprintln!("lift={lift:?} open={open:?} shots={shots:?}");
    // She attacks as soon as the glide is over, within a wind-up of the skill's opening.
    assert!(shots[0] - open.unwrap() <= 11);
    assert!(shots.len() >= 31);
    assert!(shots.windows(2).all(|x| x[1] - x[0] == 21));
    assert!((10..=15).contains(&lift.unwrap()));
    assert!(lift.unwrap() < open.unwrap());
    assert!(protected);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zuole_s3_last_slash_alone_doubles_and_stuns() {
    let mut b = field("char_4121_zuole", 2, 1);
    let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    cast(&mut b);
    let hits = losses(&mut b, target, 50);
    assert_eq!(hits[0].0, 8);
    assert_eq!(
        hits.iter().map(|x| x.0 - hits[0].0).collect::<Vec<_>>(),
        [0, 9, 12, 15, 18, 21, 30]
    );
    assert!(
        hits[..6]
            .iter()
            .all(|x| !x.2 && (x.1 - hits[0].1).abs() < 1e-6)
    );
    assert!(hits[6].2 && (hits[6].1 - 2. * hits[0].1).abs() < 1e-6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_crown_swallows_at_loop_end_then_upgrades() {
    let mut b = field("char_450_necras", 2, 5);
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j)
        .collect();
    let target = enemies[4];
    for &j in &enemies[..4] {
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 200000.));
    }
    for _ in 0..30 {
        support::step(&mut b).unwrap();
    }
    let live = |b: &Battle| {
        b.actors()
            .iter()
            .filter(|a| a.alive && a.key() == "token_10043_necras_skeltn")
            .count()
    };
    let mut count = live(&b);
    assert_eq!(count, 3);
    cast(&mut b);
    let mut hits = vec![];
    let mut eats = vec![];
    let mut upgrade = None;
    let mut end = None;
    for f in 1..=135 {
        let hp = b.actors()[target].hp();
        support::step(&mut b).unwrap();
        if hp - b.actors()[target].hp() > 3500. {
            hits.push(f);
        }
        if live(&b) < count {
            eats.push(f);
            count = live(&b);
        }
        if b.actors()
            .iter()
            .any(|a| a.buffs().iter().any(|x| x.key == "necras:dragonUp"))
        {
            upgrade.get_or_insert(f);
        }
        if !hits.is_empty() && !b.actors()[0].active {
            end.get_or_insert(f);
        }
    }
    eprintln!("hits={hits:?} eats={eats:?} upgrade={upgrade:?} end={end:?}");
    assert_eq!(hits, [42, 90]);
    assert_eq!(hits[1] - hits[0], 48);
    assert_eq!(eats, [hits[0] + 30, hits[1] + 30]);
    assert_eq!(upgrade, Some(eats[0] + 1));
    assert_eq!(end, Some(eats[1]));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_interrupted_before_the_event_cannot_land_crown() {
    let mut b = field("char_450_necras", 2, 1);
    let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    cast(&mut b);
    let mut hits = losses(&mut b, target, 30);
    assert!(b.actors()[0].active);
    b.end_skill(0);
    hits.extend(losses(&mut b, target, 85));
    assert!(hits.iter().all(|x| x.1 < 3500.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametail_red_pine_strikes_twice_on_the_fixed_clip() {
    let mut b = field("chess_char_5_24_b", 1, 1);
    let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    cast(&mut b);
    assert!(
        b.actors()[0]
            .buffs()
            .iter()
            .any(|x| x.key == "flamtl:redPineAura")
    );
    let hits = losses(&mut b, target, 31);
    assert_eq!(hits[0].0, 17);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[1].0 - hits[0].0, 6);
    assert!((hits[0].1 - hits[1].1).abs() < 1e-6);
    assert!(hits[0].2 && hits[1].2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorn_tide_staggers_enemies_but_each_keeps_a_one_second_period() {
    let mut b = field("chess_char_6_01_b", 1, 3);
    let targets: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j)
        .collect();
    assert_eq!(targets.len(), 3);
    #[derive(Debug, Default)]
    struct Alchemy(Vec<usize>);
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, hit, _| {
        if hit.tags.contains(&"alchemy") {
            let frame = (b.time() / simcore_engine::engine::Frame::FIELD.seconds).round() as usize;
            b.actor_mut(j)
                .content_mut()
                .get_or_default::<Alchemy>()
                .0
                .push(frame);
        }
    });
    #[derive(Debug, Default)]
    struct ZoneEntry(usize);
    b.hooks_mut().on_skill_spell.on(0, false, |b, i, _| {
        if i == 0 {
            // All three enemies are on the spawn tile of the zone. The
            // first membership check runs one tick after the spell.
            let frame = (b.time() / simcore_engine::engine::Frame::FIELD.seconds).round() as usize;
            b.actor_mut(i).content_mut().get_or_default::<ZoneEntry>().0 = frame + 1;
        }
    });
    // Inject just one charge so the second zone cannot overlap this one.
    let a = &b.actors()[0];
    let needed = a.skill_definition().unwrap().cost - a.skill_points();
    b.gain_skill_points(0, needed, SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..108 {
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.actors()[0].skill_casts(), 1);
    let ticks: Vec<_> = targets
        .iter()
        .map(|&j| &b.actors()[j].content().get::<Alchemy>().unwrap().0)
        .collect();
    let entry = b.actors()[0].content().get::<ZoneEntry>().unwrap().0;
    eprintln!("entry={entry} ticks={ticks:?}");
    assert!(ticks.iter().all(|v| (entry..=entry + 30).contains(&v[0])));
    assert!(
        ticks
            .iter()
            .all(|v| v.len() >= 2 && v.windows(2).all(|w| w[1] - w[0] == 30))
    );
    assert!(ticks.iter().any(|v| v[0] != ticks[0][0]));

    // With this fixture seed the new draw differs from both the first
    // delay and the next tick of the original clock.
    let j = targets[0];
    let pos = b.actors()[j].position();
    let count = ticks[0].len();
    let initial_delay = ticks[0][0] - entry;
    let old_next = ticks[0][count - 1] + 30;
    b.reposition_enemy(j, (pos.0 - 6., pos.1));
    for _ in 0..5 {
        support::step(&mut b).unwrap();
    }
    b.reposition_enemy(j, pos);
    let reentry = (b.time() / simcore_engine::engine::Frame::FIELD.seconds).round() as usize;
    for _ in 0..31 {
        support::step(&mut b).unwrap();
    }
    let hits = &b.actors()[j].content().get::<Alchemy>().unwrap().0;
    let next = hits[count];
    eprintln!("reentry={reentry} next={next} old_next={old_next}");
    assert!((reentry..=reentry + 30).contains(&next));
    assert_ne!(next, old_next);
    assert_ne!(next - reentry, initial_delay);
    assert_eq!(b.actors()[0].skill_casts(), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_s2_projectile_flight_depends_on_distance() {
    let timing = [1., 3.].map(|distance| {
        let mut b = field("char_1015_aglna2", 1, 1);
        let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        let (x, y) = b.actors()[0].position();
        b.reposition_enemy(target, (x + distance, y));
        watch_skill_shots(&mut b);
        cast(&mut b);
        for _ in 0..210 {
            let step_time = b.time();
            let hp = b.actors()[target].hp();
            support::step(&mut b).unwrap();
            if b.actors()[0].active && b.actors()[target].hp() < hp {
                let launch = b.actors()[0].content().get::<Launches>().unwrap().0[0];
                let dt = simcore_engine::engine::Frame::FIELD.seconds;
                return (
                    (launch / dt).round() as i32,
                    ((step_time - launch) / dt).round() as i32,
                );
            }
        }
        panic!("missing S2 hit");
    });
    eprintln!("(launch,flight)={timing:?}");
    assert_eq!(timing[0].0, timing[1].0);
    assert!(timing[0].1 > 0);
    assert_eq!(timing[1].1 - timing[0].1, 6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametail_reselects_between_red_pine_strikes() {
    let mut b = field("chess_char_5_24_b", 1, 2);
    let mut enemies = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j);
    let first = enemies.next().unwrap();
    let second = enemies.next().unwrap();
    let pos = b.actors()[first].position();
    let outside = (pos.0 + 5., pos.1);
    b.reposition_enemy(second, outside);
    let hp = b.actors()[second].hp();
    cast(&mut b);
    let hits = losses(&mut b, first, 17);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].2);
    assert_eq!(b.actors()[second].hp(), hp);
    let old_hp = b.actors()[first].hp();
    b.reposition_enemy(first, outside);
    b.reposition_enemy(second, pos);
    let next = losses(&mut b, second, 6);
    assert_eq!(next, [(6, hits[0].1, true)]);
    assert_eq!(b.actors()[first].hp(), old_hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn necras_control_during_windup_interrupts_only_that_crown() {
    use simcore_model::combat::Status;
    for (status, seconds) in [(Status::Stun, 0.2), (Status::Freeze, 0.6)] {
        let mut b = field("char_450_necras", 2, 1);
        let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        cast(&mut b);
        let _ = losses(&mut b, target, 30);
        b.status(target, 0, status, seconds);
        assert!(b.actors()[0].flag(Flag::Stun));
        assert!(b.actors()[0].active);
        let hits = losses(&mut b, target, 70);
        let crowns: Vec<_> = hits
            .iter()
            .filter(|x| x.1 > 3500.)
            .map(|x| x.0 + 30)
            .collect();
        assert_eq!(crowns, [90], "{status:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_default_s1_and_s3_have_tracking_projectiles() {
    let flights = [(1, false), (0, true), (2, true)].map(|(skill, active)| {
        let mut b = setup("char_1015_aglna2", skill, 1, None, 6);
        let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        b.hooks_mut().on_attack.on(0, false, move |b, i, _, _, _| {
            if i == 0 && b.actors()[i].active == active {
                let now = b.time();
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Launches>()
                    .0
                    .push(now);
            }
        });
        if skill == 2 {
            cast(&mut b);
        }
        for _ in 0..240 {
            let now = b.time();
            let hp = b.actors()[target].hp();
            support::step(&mut b).unwrap();
            if b.actors()[target].hp() < hp
                && let Some(shots) = b.actors()[0].content().get::<Launches>()
            {
                let dt = simcore_engine::engine::Frame::FIELD.seconds;
                return ((now - shots.0[0]) / dt).round() as i32;
            }
        }
        panic!("missing attack for slot {skill}, active={active}");
    });
    assert_eq!(flights, [3, 3, 3]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zuole_s1_separates_the_extra_slashes() {
    let rounds = [0.95, 0.65, 0.30].map(|ratio| {
        let mut b = setup("char_4121_zuole", 0, 1, None, 1);
        let hp = b.actors()[0].effective_max_hp() * ratio;
        b.actor_mut(0).set_current_hp(hp);
        let cost = b.actors()[0].skill_definition().unwrap().cost;
        b.gain_skill_points(0, cost, SpSource::Init, SpGainOptions::IGNORE_LOCK);
        // Watch the first replacement from before the enemy spawns.
        let mut hits = Vec::new();
        for frame in 1..=55 {
            let hp = b
                .actors()
                .iter()
                .find(|a| a.is_enemy())
                .map_or(100000., |a| a.hp());
            support::step(&mut b).unwrap();
            if let Some(e) = b.actors().iter().find(|a| a.is_enemy())
                && hp > e.hp()
            {
                hits.push((frame, hp - e.hp()));
            }
            if hits.first().is_some_and(|x| frame == x.0 + 8) {
                break;
            }
        }
        eprintln!(
            "ratio={ratio} hits={hits:?} casts={}",
            b.actors()[0].skill_casts()
        );
        assert_eq!(b.actors()[0].skill_casts(), 1);
        let first = hits[0].0;
        assert!(hits.iter().all(|x| (x.1 - hits[0].1).abs() < 1e-6));
        hits.into_iter().map(|x| x.0 - first).collect::<Vec<_>>()
    });
    assert_eq!(rounds, [vec![0], vec![0, 3], vec![0, 3, 6]]);
}

// 山 S3 knocks back with its second strike.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mountain_s3_knocks_back_with_the_second_strike() {
    let mut b = field("chess_char_4_19_a", 2, 1);
    let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    cast(&mut b);
    let start = b.actors()[target].x;
    let mut strikes = 0;
    for _ in 0..150 {
        let hp = b.actors()[target].hp();
        support::step(&mut b).unwrap();
        strikes += usize::from(b.actors()[target].hp() < hp);
        if b.actors()[target].x > start + 0.05 {
            break;
        }
    }
    assert_eq!(strikes, 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bagpipe_rolls_her_talent_at_every_strike() {
    #[derive(Debug, Default)]
    struct Strikes(Vec<(u32, f64)>);
    let mut b = field("char_222_bpipe", 1, 2);
    b.hooks_mut().on_damage_calculate.on(-100, false, |b, _, hit| {
        if hit.source == Some(0) && hit.is_skill {
            let strike = (b.tick, hit.amount / b.actors()[0].attack());
            b.content_mut().get_or_default::<Strikes>().0.push(strike);
        }
    });
    for _ in 0..14 {
        cast(&mut b);
        for _ in 0..60 {
            support::step(&mut b).unwrap();
        }
    }
    let strikes = &b.content().get::<Strikes>().unwrap().0;
    let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
    let extra: Vec<_> = strikes.iter().filter(|s| near(s.1, 1.3)).map(|s| s.0).collect();
    let main: Vec<_> = strikes.iter().filter(|s| !near(s.1, 1.3)).collect();
    let base = main.iter().map(|s| s.1).fold(f64::INFINITY, f64::min);
    let boosted: Vec<_> = main.iter().filter(|s| near(s.1, base * 1.3)).map(|s| s.0).collect();
    assert_eq!(boosted, extra);
    // The two strikes of one cast do not share a roll.
    assert!(main.chunks(2).any(|pair| !near(pair[0].1, pair[1].1)), "{main:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_status_of_a_double_strike_comes_with_the_first() {
    for (id, key) in [("chess_char_6_07_a", "bind"), ("char_1050_chen3", "silence")] {
        let mut b = field(id, 0, 1);
        let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        cast(&mut b);
        let held = |b: &Battle| b.actors()[target].buffs().iter().any(|f| f.status_key() == key);
        assert!(!held(&b));
        let mut hits = 0;
        for _ in 0..90 {
            let hp = b.actors()[target].hp();
            support::step(&mut b).unwrap();
            hits += usize::from(b.actors()[target].hp() < hp);
            if held(&b) {
                break;
            }
        }
        assert!(held(&b), "{id}");
        assert_eq!(hits, 1, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mountain_selects_one_group_per_swing_until_departure() {
    use crate::attack_field as lane;
    #[derive(Default, Debug)]
    struct Volley(Vec<(u32, usize)>);

    for leave in [false, true] {
        let mut b = lane::field(vec![lane::op("chess_char_4_19_b", 2, 4)], 5, 8);
        lane::step(&mut b, 30);
        b.hooks_mut().on_damage_output.on(0, false, |b, j, d, _| {
            if d.source == Some(0) && d.is_attack() && d.is_skill && let Some(n) = d.source_attack() {
                b.content_mut().get_or_default::<Volley>().0.push((n, j));
            }
        });
        lane::cast(&mut b);
        for _ in 0..180 {
            lane::step(&mut b, 1);
            if b.content().get::<Volley>().is_some() {
                break;
            }
        }
        let first = b.content().get::<Volley>().unwrap().0.clone();
        assert!(first.len() >= 2);
        for &(_, j) in &first[..2] {
            b.lose_hp(j, 1e8, None, &[]);
        }
        if leave {
            lane::exit(&mut b, 0, false);
        }
        lane::step(&mut b, 22);
        let all = &b.content().get::<Volley>().unwrap().0;
        let next: Vec<_> = all[first.len()..].iter().filter(|(n, _)| *n == first[0].0).collect();
        assert_eq!(next.len(), if leave { 0 } else { first.len() }, "{all:?}");
        assert_eq!(next.iter().collect::<std::collections::BTreeSet<_>>().len(), next.len(), "{all:?}");
    }
}
