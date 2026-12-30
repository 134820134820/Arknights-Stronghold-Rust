// A co-op seat that plays alone for its part of the team.
use super::*;
use crate::{
    flow::{boss_rounds::BossResolution, phases::Flow},
    match_state::Phase,
};
use std::collections::BTreeMap;

fn beaten(team_lp: f64) -> BossResolution {
    BossResolution {
        hp: 0.,
        team_lp,
        overtime_applied: 0.,
        by_player: BTreeMap::new(),
        cumulative_damage: BTreeMap::new(),
    }
}

/// The hidden round uses team life and layers scaled by the seat’s share.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_lone_co_op_seat_is_held_to_its_share_of_the_team() {
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    let mut m = seeded_game(gd.clone(), 6);
    assert_eq!((m.players.len(), m.hidden_limits()), (1, (1200., 1.)));
    m.state.round = gd.boss_round();
    m.state.hidden_boss_id = Some("boss_8".into());
    m.state.boss_pool = json!({"hp":1.,"maxHp":1.});
    m.state.hidden_layer_sum = 301.;
    let mut flow = Flow::new(m).unwrap();
    flow.game.state.phase = Phase::FinalAssault;
    assert!(!flow.can_open_hidden(&beaten(2.)));
    let start = gd.boss_overtime_start(gd.boss_round());
    let lost = |flow: &Flow, seconds: f64| flow.game.overtime_lives((start + seconds) * gd.leader_time_scale());
    assert_eq!([1.1, 4.1, 8.1].map(|t| lost(&flow, t)), [1., 4., 8.]);
    flow.game.set_team_share(0.25).unwrap();
    assert_eq!([1.1, 3.9, 4.1, 8.1].map(|t| lost(&flow, t)), [0., 0., 1., 2.]);
    assert!(flow.can_open_hidden(&beaten(1.)));
    assert!(!flow.can_open_hidden(&beaten(0.)));
    flow.game.state.hidden_layer_sum = 300.;
    assert!(!flow.can_open_hidden(&beaten(2.)));
}

/// A team of four needs more than one life in common.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_full_team_does_not_reach_the_hidden_round_on_one_life() {
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    let seats = (0..4).map(|i| Seat::from_account(i, &json!({})).unwrap()).collect();
    let mut m = Match::new(gd.clone(), MatchOptions { seed: 6 }, seats).unwrap();
    m.state.round = gd.boss_round();
    m.state.hidden_boss_id = Some("boss_8".into());
    m.state.hidden_layer_sum = 1201.;
    let mut flow = Flow::new(m).unwrap();
    flow.game.state.phase = Phase::FinalAssault;
    assert!(!flow.can_open_hidden(&beaten(1.)));
    assert!(flow.can_open_hidden(&beaten(2.)));
}

/// Solo rules are already made for one seat, and a full co-op team has no share to stand for.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_a_lone_co_op_seat_takes_a_share_of_a_team() {
    let game = |mode| seeded_game(release().modes.get(mode).unwrap(), 6);
    let mut solo = game("mode_single_20");
    assert!(solo.set_team_share(0.25).is_err());
    assert_eq!(solo.team_share, None);
    let mut lone = game("mode_multi_abyss");
    assert!([0., 1.5, f64::NAN].iter().all(|&x| lone.set_team_share(x).is_err()));
    assert!(lone.set_team_share(1.).is_ok());
    let seats = (0..2).map(|i| Seat::from_account(i, &json!({})).unwrap()).collect();
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    let mut pair = Match::new(gd, MatchOptions { seed: 6 }, seats).unwrap();
    assert!(pair.set_team_share(0.5).is_err());
}

/// The seat of a team of two or more has a pair in the first leader group, which brings both leaders of a level.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seat_that_stands_for_part_of_a_team_fights_beside_its_pair() {
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    for (boss, level) in [
        ("boss_2", "h07_02"),
        ("boss_13", "h07_10"),
        ("boss_17", "h07_11"),
        ("boss_9", "h08_02"),
        ("boss_16", "h08_06"),
    ] {
        let hidden = level.starts_with("h08");
        for (share, first_group) in [(None, 1), (Some(1.), 1), (Some(0.5), 2), (Some(0.25), 2)] {
            let mut m = seeded_game(gd.clone(), 6);
            if let Some(share) = share {
                m.set_team_share(share).unwrap();
            }
            m.state.round = if hidden { gd.hidden_round().unwrap() } else { gd.boss_round() };
            m.state.boss_id = Some(boss.into());
            m.state.hidden_boss_id = Some(boss.into());
            m.plan_boss_waves();
            let specs = m.start_final_assault(hidden).unwrap();
            assert_eq!(specs.len(), 1);
            let header = specs[0].header();
            assert_eq!(header["waveId"], format!("act3autochess_{level}"));
            assert_eq!(header["boss"]["firstGroup"], first_group, "{level} {share:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_leader_battle_costs_the_team_and_no_seat() {
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    let seats = (0..4)
        .map(|i| Seat::from_account(i, &json!({})).unwrap())
        .collect();
    let mut m = Match::new(gd.clone(), MatchOptions { seed: 6 }, seats).unwrap();
    for (p, lp) in m.players.iter_mut().zip([0., 15., 10., 20.]) {
        p.lp = lp;
        p.alive = lp > 0.;
    }
    m.state.boss_id = Some("boss_3".into());
    m.state.hidden_boss_id = Some("boss_10".into());
    m.state.round = gd.boss_round();
    m.plan_boss_waves();
    let mut flow = Flow::new(m).unwrap();
    let own = |flow: &Flow| flow.game.players.iter().map(|p| p.lp).collect::<Vec<_>>();
    assert_eq!(flow.game.team_life(), 45.);
    assert_eq!(flow.game.team_life_in_view(), Some(45.));

    flow.game.start_final_assault(false).unwrap();
    flow.finish_final(&[], &beaten(30.));
    assert_eq!(own(&flow), [0., 15., 10., 20.]);
    assert_eq!(flow.game.alive_players().count(), 3);
    assert_eq!(flow.game.team_life(), 30.);
    assert_eq!(flow.game.team_life_in_view(), Some(30.));

    // The hidden leader is met on what is left, also when the pool is smaller than one seat's own lives.
    flow.game.state.round = gd.hidden_round().unwrap();
    flow.game.plan_boss_waves();
    flow.game.start_final_assault(true).unwrap();
    assert_eq!(flow.game.team_life(), 30.);
    flow.finish_final(&[], &beaten(0.));
    assert_eq!(own(&flow), [0., 15., 10., 20.]);
    assert_eq!(flow.game.alive_players().count(), 3);
    assert_eq!(flow.game.team_life_in_view(), Some(0.));
}

/// The view gives a team's common life in leader rounds only, and every seat its own life in all of them.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_view_tells_the_common_life_from_the_own_one() {
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    let seats = (0..4).map(|i| Seat::from_account(i, &json!({})).unwrap()).collect();
    let mut m = Match::new(gd.clone(), MatchOptions { seed: 6 }, seats).unwrap();
    for (ps, lp) in m.players.iter_mut().zip([15., 10., 20., 0.]) {
        ps.lp = lp;
        ps.alive = lp > 0.;
    }
    for (round, pool, common) in [
        (gd.boss_round() - 1, None, Value::Null),
        (gd.boss_round(), None, json!(45.)),
        (gd.hidden_round().unwrap(), Some(30.), json!(30.)),
    ] {
        m.state.round = round;
        m.state.team_lp = pool;
        for seat in 0..3 {
            let seen = crate::decision::after_action(&m, seat).unwrap();
            assert_eq!(seen["teamLp"], common, "round {round}");
            assert_eq!(seen["self"]["lp"], m.players[seat].lp);
            for ally in crate::array(&seen["allies"]) {
                assert_eq!(ally["lp"], m.players[ally["seat"].as_u64().unwrap() as usize].lp);
            }
        }
    }
}

/// Times its share, the common life that a lone seat sees is what the seat has left, after leaks and overtime alike.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_lone_seat_sees_the_life_of_a_whole_team() {
    let gd = release().modes.get("mode_multi_abyss").unwrap();
    let mut m = seeded_game(gd.clone(), 6);
    let share = 0.25;
    m.set_team_share(share).unwrap();
    m.players[0].lp = 7.;
    m.state.round = gd.boss_round();
    let seen = |m: &Match| {
        let view = crate::decision::after_action(m, 0).unwrap();
        assert_eq!(view["self"]["lp"], 7.);
        view["teamLp"].as_f64().unwrap()
    };
    assert_eq!(seen(&m), 28.);
    for left in [6., 3., 1., 0.] {
        m.state.team_lp = Some(left);
        assert_eq!(seen(&m) * share, left);
    }
}
