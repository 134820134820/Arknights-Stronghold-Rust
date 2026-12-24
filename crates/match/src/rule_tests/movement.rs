//! Movement rules on real season pieces.
use super::*;
use crate::{decision, flow::phases::DecisionKind, match_state::Phase};

fn prep() -> Match {
    let mut g = game(release().modes.get("mode_single_20").unwrap());
    g.state.bond_choice = None;
    g.set_disabled_bonds(vec![]);
    g.state.stage_id = Some("act3autochess_m02".into());
    g.state.phase = Phase::Prep;
    g.state.round = 1;
    g.players[0].funds = 30.;
    g
}

fn acquire(g: &mut Match, id: &str) -> u64 {
    g.acquire_chess(0, id, false, "test").unwrap()
}

fn act(g: &mut Match, action: Value) {
    let step = g
        .plan_move(0, &action)
        .unwrap_or_else(|e| panic!("{action}: {e}"));
    g.play_moves(0, &[step]).unwrap();
}

fn token(g: &Match, owner: u64) -> &Piece {
    g.players[0]
        .hand
        .iter()
        .flatten()
        .find(|p| p.owner_uid == Some(owner))
        .unwrap()
}

/// Hold every combat input fixed except the order of two eligible reserves.
/// A lethal hit on Fang must bring in the rightmost one.
#[test]
#[ignore = "needs SIMCORE_DATA"]
fn reordering_reserves_changes_the_unit_called_into_battle() {
    let mut g = prep();
    let carrier = acquire(&mut g, "chess_char_3_20_a");
    act(&mut g, json!(["deploy", carrier, 10, 4, "RIGHT"]));
    let first = acquire(&mut g, "chess_char_1_04_a"); // 野鬃
    let second = acquire(&mut g, "chess_char_2_06_a"); // 砾
    let called = |g: &mut Match| {
        let player = g.battle_input(0, "L", 0, &Default::default(), false);
        let spec = g.battle_header(json!({
            "fieldId":"n:p","rect":{"r0":9,"r1":12,"c0":0,"c1":10},"timeLimit":30,
            "players":[player],"flags":{"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0},
            "routes":[{"motion":"WALK","start":[10,5],"end":[10,2],"checkpoints":[["WAIT",1000]]}],
            "spawns":[{"time":1,"enemyKey":"enemy_1403_gunsho","count":1,"routeIndex":0}],
            "enemyOverrides":{"enemy_1403_gunsho":{"stats":{"atk":1000000,"maxHp":1000000}}}
        }));
        let mut field = simcore::engine::Battle::prepare(&spec, &release().pack)
            .unwrap()
            .build()
            .unwrap();
        while field.result().is_none() && field.tick() < 1000 {
            field.step().unwrap();
        }
        let dump = field.dump();
        let actors = crate::array(&dump["actors"]);
        assert!(
            actors
                .iter()
                .any(|a| a["uid"] == carrier && a["alive"] == false)
        );
        actors
            .iter()
            .filter_map(|a| a["uid"].as_u64())
            .filter(|uid| *uid == first || *uid == second)
            .collect::<Vec<_>>()
    };
    assert_eq!(called(&mut g), [first]);
    let at = g.players[0]
        .hand
        .iter()
        .position(|q| q.as_ref().is_some_and(|p| p.uid == first))
        .unwrap();
    act(&mut g, json!(["reorder", second, at]));
    assert_eq!(called(&mut g), [second]);
    act(&mut g, json!(["reorder", second, 0]));
    assert_eq!(called(&mut g), [first]);
    assert_eq!(board(&g, carrier), Some((10, 4)));
    for bad in [
        json!(["reorder", second, 0]),
        json!(["reorder", second, 10]),
        json!(["reorder", carrier, 1]),
    ] {
        assert!(g.plan_move(0, &bad).is_err());
    }
}

fn board(g: &Match, uid: u64) -> Option<(i32, i32)> {
    g.players[0]
        .board
        .iter()
        .find(|(_, p)| p.uid == uid)
        .and_then(|(k, _)| board::parse_key(k))
}

#[test]
#[ignore = "needs SIMCORE_DATA"]
fn summon_stays_if_still_legal_after_owner_move_swap_or_turn() {
    let mut g = prep();
    let a = acquire(&mut g, "chess_char_2_17_a");
    let b = acquire(&mut g, "chess_char_1_07_a");
    assert!(g.players[0].board.is_empty());
    act(&mut g, json!(["deploy", a, 10, 4, "RIGHT"]));
    let t = token(&g, a).uid;
    act(&mut g, json!(["deploy", t, 10, 6, "DOWN"]));
    let step = json!(["move", a, 11, 4, "RIGHT"]);
    // A layout retaining a legal token must not schedule an extra redeploy.
    let keep = (a, "token_10037_mitm_trshrb".to_owned(), (10, 6), "DOWN");
    let layout = g
        .plan_moves_to(0, &[(a, (11, 4), "RIGHT")], &[keep])
        .unwrap();
    assert_eq!(layout, [g.plan_move(0, &step).unwrap()]);
    act(&mut g, step);
    assert_eq!(board(&g, t), Some((10, 6)));
    act(&mut g, json!(["deploy", b, 10, 4, "LEFT"]));
    act(&mut g, json!(["move", b, 11, 4, "RIGHT"]));
    assert_eq!(board(&g, a), Some((10, 4)));
    assert_eq!(board(&g, t), Some((10, 6)));
    act(&mut g, json!(["turn", a, 10, 4, "LEFT"]));
    assert_eq!(board(&g, t), None);
    assert_eq!(token(&g, a).uid, t);
    assert!(
        g.plan_move(0, &json!(["deploy", t, 10, 6, "RIGHT"]))
            .is_err()
    );
    act(&mut g, json!(["withdraw", a]));
    assert!(g.players[0].find(t).is_none());
    act(&mut g, json!(["deploy", a, 10, 4, "RIGHT"]));
    assert_ne!(token(&g, a).uid, t);
}

#[test]
#[ignore = "needs SIMCORE_DATA"]
fn full_hand_can_use_own_stack_but_never_another_owners() {
    let mut g = prep();
    let a = acquire(&mut g, "chess_char_2_17_a");
    let b = acquire(&mut g, "chess_char_1_07_a");
    act(&mut g, json!(["deploy", a, 10, 4, "RIGHT"]));
    act(&mut g, json!(["deploy", b, 11, 4, "RIGHT"]));
    let stack = token(&g, a).uid;
    for i in 0..g.players[0].hand.len() {
        if g.players[0].hand[i].is_none() {
            let p = chess(&mut g, "chess_char_1_02_a");
            g.players[0].hand[i] = Some(p);
        }
    }
    assert!(g.plan_move(0, &json!(["withdraw", b])).is_err());
    // A bench-to-field exchange needs no empty hand slot. The outgoing
    // operator takes the released slot without stealing another owner's stack.
    let mut swapped = g.clone();
    let incoming = swapped.players[0]
        .hand
        .iter()
        .flatten()
        .find(|p| p.kind == PieceKind::Chess)
        .unwrap()
        .uid;
    act(&mut swapped, json!(["deploy", incoming, 11, 4, "RIGHT"]));
    assert_eq!(board(&swapped, incoming), Some((11, 4)));
    assert!(swapped.players[0].hand.iter().flatten().any(|p| p.uid == b));
    assert_eq!(token(&swapped, a).uid, stack);
    let direct = g.plan_move(0, &json!(["withdraw", a])).unwrap();
    assert_eq!(
        g.players[0].hand[direct.idx.unwrap()].as_ref().unwrap().uid,
        stack
    );
    let layout = g.plan_moves_to(0, &[(b, (11, 4), "RIGHT")], &[]).unwrap();
    assert_eq!(layout, vec![direct]);
    g.play_moves(0, &layout).unwrap();
    assert!(g.players[0].find(stack).is_none());
    assert!(g.players[0].hand.iter().flatten().any(|p| p.uid == a));
    assert_eq!(board(&g, b), Some((11, 4)));
}

#[test]
#[ignore = "needs SIMCORE_DATA"]
fn splitting_and_restacking_uses_owner_not_token_kind_alone() {
    let mut g = prep();
    let a = acquire(&mut g, "chess_char_4_22_a");
    let b = acquire(&mut g, "chess_char_4_22_a");
    act(&mut g, json!(["deploy", a, 10, 4, "RIGHT"]));
    act(&mut g, json!(["deploy", b, 11, 4, "RIGHT"]));
    let stack = token(&g, a).uid;
    let n = token(&g, a).count();
    assert!(n > 1);
    act(&mut g, json!(["deploy", stack, 10, 6, "RIGHT"]));
    let copy = g.players[0]
        .board
        .iter()
        .find(|(_, p)| p.owner_uid == Some(a))
        .unwrap()
        .1
        .uid;
    assert_ne!(stack, copy);
    assert_eq!(token(&g, a).count(), n - 1);
    assert_eq!(token(&g, b).count(), n);
    act(&mut g, json!(["withdraw", copy]));
    assert_eq!((token(&g, a).uid, token(&g, a).count()), (stack, n));
    assert!(g.players[0].find(copy).is_none());
    act(&mut g, json!(["deploy", stack, 10, 6, "RIGHT"]));
    g.step_preparation(0, &json!(["sell", a])).unwrap();
    assert_eq!(g.players[0].token_count_of(a, "token_10003_cgbird_bird"), 0);
    assert_eq!(token(&g, b).count(), n);
}

#[test]
#[ignore = "needs SIMCORE_DATA"]
fn promotion_inherits_a_fielded_copy_but_never_fields_a_hand_only_purchase() {
    for deployed in [true, false] {
        let mut g = prep();
        let id = "chess_char_2_17_a";
        let a = acquire(&mut g, id);
        if deployed {
            act(&mut g, json!(["deploy", a, 10, 4, "LEFT"]));
        }
        let b = acquire(&mut g, id);
        let elite = acquire(&mut g, id);
        assert!(g.players[0].find(a).is_none() && g.players[0].find(b).is_none());
        assert_eq!(board(&g, elite), deployed.then_some((10, 4)));
        assert_eq!(g.players[0].token_count_of(a, "token_10037_mitm_trshrb"), 0);
        if deployed {
            assert_eq!(token(&g, elite).owner_uid, Some(elite));
        }
        let frame = decision::view(&g, 0, DecisionKind::Prep).unwrap();
        let me = &frame["observation"]["self"];
        // The promotion's reward is pending, and the board stays open under it.
        assert!(!me["shop"]["offer"].is_null());
        assert_eq!(me["canArrange"], true);
        assert_eq!(
            g.plan_move(0, &json!(["withdraw", elite])).is_ok(),
            deployed
        );
    }
}

/// A deployed Mitm with its trshrb on (10, 6), and no free hand slot.
fn summon_out_with_full_hand() -> (Match, u64, u64) {
    let mut g = prep();
    let a = acquire(&mut g, "chess_char_2_17_a");
    act(&mut g, json!(["deploy", a, 10, 4, "RIGHT"]));
    let t = token(&g, a).uid;
    act(&mut g, json!(["deploy", t, 10, 6, "DOWN"]));
    for i in 0..g.players[0].hand.len() {
        assert!(g.players[0].hand[i].is_none());
        let p = chess(&mut g, "chess_char_1_02_a");
        g.players[0].hand[i] = Some(p);
    }
    (g, a, t)
}

/// An operator's drag or turn is never refused over its summons: one out of reach leaves the field, and takes the
/// next hand slot that frees up.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn out_of_reach_summon_waits_for_a_hand_slot_instead_of_the_overflow() {
    let id = "token_10037_mitm_trshrb";
    for step in [
        json!(["turn", 0, 10, 4, "LEFT"]),
        json!(["move", 0, 11, 4, "LEFT"]),
        json!(["move", 0, 10, 6, "RIGHT"]), // trades places with its own summon
    ] {
        let (mut g, a, _) = summon_out_with_full_hand();
        let mut step = step;
        step[1] = json!(a);
        act(&mut g, step);
        assert_eq!(g.players[0].token_count_of(a, id), 0);
        assert!(g.players[0].temp.iter().all(Option::is_none));
        let frame = decision::view(&g, 0, DecisionKind::Prep).unwrap();
        assert_eq!(frame["observation"]["self"]["overflowWarning"], false);

        let sold = g.players[0].hand[3].as_ref().unwrap().uid;
        g.step_preparation(0, &json!(["sell", sold])).unwrap();
        assert_eq!(g.players[0].token_count_of(a, id), 1);
        assert_eq!(
            g.players[0].hand[3].as_ref().unwrap().owner_uid,
            Some(a),
            "back in the freed slot"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn layout_moves_a_summon_before_its_owner_leaves_it_behind() {
    let (g, a, t) = summon_out_with_full_hand();
    let id = "token_10037_mitm_trshrb";
    let mut reached = 0;
    for (r, c) in (9..=12).flat_map(|r| (0..=10).map(move |c| (r, c))) {
        let mut now = g.clone();
        let mut later = g.clone();
        let there = |g: &mut Match| {
            g.plan_move(0, &json!(["move", t, r, c, "DOWN"]))
                .and_then(|step| g.play_moves(0, &[step]))
                .is_ok()
        };
        if !there(&mut now) {
            continue;
        }
        act(&mut now, json!(["turn", a, 10, 4, "LEFT"]));
        if board(&now, t) != Some((r, c)) {
            continue;
        }
        let goal = [(a, id.to_owned(), (r, c), "DOWN")];
        let steps = later
            .plan_moves_to(0, &[(a, (10, 4), "LEFT")], &goal)
            .unwrap();
        assert_eq!(steps.len(), 2);
        later.play_moves(0, &steps).unwrap();
        assert_eq!(board(&later, t), Some((r, c)));
        reached += 1;
    }
    assert!(reached > 0);
}
