use serde_json::{Value, json};
use simcore_model::rng::Rng;
use simcore_session::{Action, Season, Session, random};
use std::sync::OnceLock;

fn season() -> &'static Season {
    static SEASON: OnceLock<Season> = OnceLock::new();
    SEASON.get_or_init(|| {
        let data = std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA to the season data");
        Season::open(data.as_ref()).unwrap()
    })
}

fn solo() -> Session {
    Session::reset(season(), "mode_single_20", 7, 1, &[]).unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn random_matches_end_with_a_result_in_every_kind_of_mode() {
    for (mode, seats) in [
        ("mode_single_1", 1),
        ("mode_single_20", 1),
        ("mode_multi_funny", 1),
        ("mode_multi_normal", 2),
        ("mode_multi_hard", 3),
        ("mode_multi_abyss", 4),
    ] {
        let mut game = Session::reset(season(), mode, 3, seats, &[]).unwrap();
        assert!(random::play(&mut game, &mut Rng::new(3)).unwrap() > 0);
        let result = game.result().unwrap();
        assert!(result["victory"].is_boolean(), "{mode}");
        assert_eq!(result["players"].as_array().unwrap().len(), seats);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_invalid_seat_count_is_refused_before_any_seat_is_built() {
    for (mode, seats) in [
        ("mode_single_20", 2),
        ("mode_multi_normal", 0),
        ("mode_multi_normal", 5),
        ("mode_multi_normal", usize::MAX),
    ] {
        let error = Session::reset(season(), mode, 1, seats, &[]).err().unwrap();
        assert!(error.contains("one to four"), "{error}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_seat_that_stands_for_a_part_of_the_team_sees_its_share() {
    let share = |share| Session::reset_share(season(), "mode_multi_abyss", 1, &[], share);
    let game = share(0.25).unwrap();
    assert_eq!(game.decision().unwrap().observation["teamShare"], 0.25);
    assert!(solo().decision().unwrap().observation["teamShare"].is_null());
    assert!(share(0.).is_err() && share(1.5).is_err());
    assert!(Session::reset_share(season(), "mode_single_20", 1, &[], 0.25).is_err());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_fork_plays_on_like_the_original_until_it_is_reseeded() {
    let mut game = solo();
    let mut fork = game.clone();
    let mut other = game.clone();
    other.reseed(99);
    for g in [&mut game, &mut fork, &mut other] {
        random::play(g, &mut Rng::new(1)).unwrap();
    }
    assert_eq!(game.result(), fork.result());
    assert_ne!(game.result(), other.result());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn refused_steps_leave_the_decision_pending() {
    let mut game = solo();
    let before = game.view();
    let id = game.decision().unwrap().id;
    let legal = game.decision().unwrap().legal[0].clone();
    for (id, action) in [
        (id + 1, Action::Menu(legal.clone())),
        (id, Action::Menu(json!(["noSuchAction"]))),
        (id, Action::Layout(json!({"pieces":[],"summons":[]}))),
    ] {
        assert!(game.step(id, action).is_err());
        assert_eq!(game.view(), before);
    }
    game.step(id, Action::Menu(legal)).unwrap();
    assert_ne!(game.decision().unwrap().id, id);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_layout_places_a_bought_operator_and_keeps_preparing() {
    let mut game = solo();
    let bought = loop {
        let d = game.decision().unwrap();
        let hand = &d.observation["self"]["hand"];
        let held = hand
            .as_array()
            .and_then(|hand| hand.iter().find(|p| p["kind"] == "chess"));
        if let Some(piece) = held {
            break piece.clone();
        }
        let action = d
            .legal
            .iter()
            .find(|a| a[0] == "buy")
            .unwrap_or(&d.legal[0]);
        let (id, action) = (d.id, action.clone());
        game.step(id, Action::Menu(action)).unwrap();
    };
    let me = game.decision().unwrap().observation["self"].clone();
    let fits = |tile: &&Value| {
        let kinds = bought["tileTypes"].as_array().unwrap();
        kinds.contains(&tile["position"])
    };
    let tile = me["deployMap"]
        .as_array()
        .unwrap()
        .iter()
        .find(fits)
        .unwrap();
    let layout = json!({"pieces":[{"uid":bought["uid"],"row":tile["row"],"col":tile["col"],
        "dir":"RIGHT"}],"summons":[]});
    let id = game.decision().unwrap().id;
    game.step(id, Action::Layout(layout.clone())).unwrap();
    let d = game.decision().unwrap();
    assert_eq!(d.kind.as_str(), "prep");
    assert_eq!(d.observation["self"]["board"][0]["uid"], bought["uid"]);
    let id = d.id;
    let again = game.step(id, Action::Layout(layout)).unwrap_err();
    assert!(again.contains("already"), "{again}");
}
