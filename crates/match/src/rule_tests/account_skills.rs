// Per-seat choices must reach both normal and merged native actors.
use super::{regulation_v3_meta_traits::season, release};
use crate::{
    board::{legal_tiles, position_class},
    flow::phases::{Boundary, DecisionKind, Flow},
    match_state::{Match, MatchOptions},
    player_state::Seat,
};
use serde_json::{Value, json};
use simcore::pack::Pack;

const PICKS: [(&str, &str, &str, u32); 9] = [
    ("chess_char_3_18_a", "char_355_ethan", "skchr_ethan_1", 0),
    ("chess_char_4_07_a", "char_2026_yu", "skchr_yu_2", 1),
    ("chess_char_5_01_a", "char_1016_agoat2", "skchr_agoat2_2", 1),
    ("chess_char_5_02_a", "char_1051_headb2", "skchr_headb2_3", 2),
    ("chess_char_5_08_a", "char_1045_svash2", "skchr_svash2_2", 1),
    ("chess_char_5_17_a", "char_202_demkni", "skchr_demkni_3", 2),
    ("chess_char_5_25_a", "char_4244_tocka", "skchr_tocka_2", 1),
    ("", "char_1035_wisdel", "skchr_wisdel_1", 0),
    ("", "char_1044_hsgma2", "skchr_hsgma2_2", 1),
];

fn start(account: Value) -> Flow {
    let gd = season();
    let seat = Seat::from_account(0, &account).unwrap();
    let game = Match::new(gd.clone(), MatchOptions { seed: 612_100_001 }, vec![seat]).unwrap();
    let mut flow = Flow::new(game).unwrap();
    loop {
        let Boundary::Decision(decision) = flow.advance().unwrap() else {
            panic!("expected first preparation");
        };
        let action = match decision.kind {
            DecisionKind::BondGroup => json!(["pickBondGroup", 0]),
            DecisionKind::InfoReady => json!(["infoReady"]),
            DecisionKind::Band => {
                let band = gd.raw()["bands"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .find(|band| gd.band_allowed(band))
                    .unwrap();
                json!(["pickBand", band])
            }
            DecisionKind::DiyBring => {
                let slots: Vec<_> = flow.game.players[0].diy.keys().collect();
                json!(["pickDiy", slots])
            }
            DecisionKind::Card => json!(["pickCard", 0]),
            DecisionKind::Prep => return flow,
        };
        flow.step(decision.id, &action).unwrap();
    }
}

fn deploy(game: &mut Match, uid: u64, id: &str) {
    let player = &game.players[0];
    let rec = player.chess(&game.gd, id).unwrap();
    let map = game.deploy_map_for(player, None);
    let mut tiles = legal_tiles(&map, position_class(rec));
    tiles.sort_unstable();
    assert!(
        tiles.into_iter().any(|(row, col)| game
            .move_piece(0, uid, &json!({"area":"board","row":row,"col":col}), None)
            .is_ok()),
        "{id}"
    );
}

fn skill(
    game: &mut Match,
    pack: &Pack,
    uid: u64,
    golden: bool,
    expect: &str,
) -> (Option<i32>, Option<i32>) {
    let input = game.normal_opts(0).unwrap();
    let row = input.players()[0]["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["uid"] == uid)
        .unwrap();
    let data = pack.chess_row(row).unwrap();
    assert_eq!(data.definition["skill"]["id"], expect);
    assert_eq!(data.definition["golden"], golden);
    let mut battle = input.prepare(pack).unwrap().build().unwrap();
    battle.step().unwrap();
    let actors = battle.dump();
    let actor = actors["actors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["uid"] == uid)
        .unwrap();
    assert!(
        actor["runtime"]
            .as_str()
            .unwrap()
            .contains(&format!("id: \"{expect}\""))
    );
    (
        row["potential"].as_i64().map(|n| n as i32),
        row["cultivate"].as_i64().map(|n| n as i32),
    )
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn account_validation_identifies_the_operator_and_the_bad_choice() {
    let gd = season();
    let start = |account: &Value| {
        let seat = Seat::from_account(0, account)?;
        Match::new(gd.clone(), MatchOptions { seed: 17 }, vec![seat])
    };
    let reject = |account: &Value, parts: &[&str]| {
        let err = start(account).err().expect("invalid account accepted");
        for part in parts {
            assert!(err.contains(part), "{err} lacks {part}");
        }
    };
    for (slot, id, module) in [
        ("chess_char_5_diy1_a", "char_4152_morphs", "uniequip_002_morphs"),
        ("chess_char_5_diy2_a", "char_1050_chen3", "uniequip_002_chen3"),
    ] {
        let account = json!({
            "ops": {id: {"potential":1,"cultivate":3}},
            "diy": {slot: {"charId":id,"skillIndex":2,"uniEquipId":module}}
        });
        for potential in [1, 6] {
            let mut valid = account.clone();
            valid["ops"][id]["potential"] = json!(potential);
            let game = start(&valid).unwrap();
            let ps = &game.players[0];
            for key in [slot.to_owned(), slot.replace("_a", "_b")] {
                let rec = ps.chess(&gd, &key).unwrap();
                assert_eq!(ps.cultivation_for(&gd, rec), Some((potential, 3)));
                let unit = json!({"chessId":key,"potential":potential,"cultivate":3,"diy":account["diy"][slot]});
                let row = release().pack.chess_row(&unit).unwrap();
                assert_eq!(row.definition["charId"], id);
            }
        }
        for (field, bad, range) in [("potential", 7, "1..=6"), ("cultivate", 4, "0..=3")] {
            let mut invalid = account.clone();
            invalid["ops"][id][field] = json!(bad);
            reject(&invalid, &[id, field, &bad.to_string(), range]);
        }
        let mut bad = account.clone();
        bad["diy"][slot]["skillIndex"] = json!(9);
        reject(&bad, &[slot, id, "skillIndex", "9", "2"]);
        let mut bad = account.clone();
        bad["diy"][slot]["uniEquipId"] = json!("bad_mod");
        reject(&bad, &[slot, id, "uniEquipId", "bad_mod", module]);
    }
    let id = "chess_char_3_18_a";
    reject(&json!({"loadout":{id:{"skill":9}}}), &[id, "skill", "9", "0"]);
    reject(&json!({"loadout":{id:{"module":"bad_mod"}}}), &[id, "module", "bad_mod", "expected"]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn five_tier_custom_picks_use_the_owners_cultivation_on_both_forms() {
    let gd = season();
    for (slot, char_id, module, potential, cultivate) in [
        (
            "chess_char_5_diy1_a",
            "char_4152_morphs",
            "uniequip_002_morphs",
            2,
            1,
        ),
        (
            "chess_char_5_diy2_a",
            "char_1050_chen3",
            "uniequip_002_chen3",
            1,
            2,
        ),
    ] {
        let account = json!({
            "ops": {char_id: {"potential": potential, "cultivate": cultivate}},
            "diy": {slot: {"charId": char_id, "skillIndex": 2, "uniEquipId": module}}
        });
        let seat = Seat::from_account(0, &account).unwrap();
        let game = Match::new(gd.clone(), MatchOptions { seed: 612_100_001 }, vec![seat]).unwrap();
        let ps = &game.players[0];
        for id in [slot.to_string(), slot.replace("_a", "_b")] {
            let rec = ps.chess(&game.gd, &id).unwrap();
            assert_eq!(
                ps.cultivation_for(&game.gd, rec),
                Some((potential, cultivate))
            );
            let loadout = ps.loadout_for(&game.gd, rec);
            assert_eq!(loadout["potential"], potential);
            assert_eq!(loadout["cultivate"], cultivate);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn account_skills_reach_normal_and_merged_combat_actors() {
    let pack = &release().pack;
    for (chess, char, expected, index) in PICKS {
        let mut account = json!({"ops":{char:{"potential":3,"cultivate":2}}});
        let id = if chess.is_empty() {
            let slot = "chess_char_6_diy1_a";
            account["diy"] = json!({slot:{"charId":char,"skillIndex":index}});
            slot
        } else {
            account["loadout"] = json!({chess:{"skill":index}});
            chess
        };
        let mut flow = start(account);
        let game = &mut flow.game;
        let uid = game.acquire_chess(0, id, false, "test").unwrap();
        deploy(game, uid, id);
        let pair = skill(game, pack, uid, false, expected);
        assert_eq!(pair, (Some(3), Some(2)), "{char}");
        let mut elite = uid;
        for _ in 1..game.gd.merge_count(id) {
            elite = game.acquire_chess(0, id, false, "test").unwrap();
        }
        assert_ne!(elite, uid);
        assert_eq!(skill(game, pack, elite, true, expected), pair);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn missing_operator_uses_the_season_stand_in() {
    let pack = &release().pack;
    let base = "chess_char_5_02_a";
    let mut flow = start(json!({"notOwned":[base]}));
    let game = &mut flow.game;
    let uid = game.acquire_chess(0, base, false, "test").unwrap();
    deploy(game, uid, base);
    assert_eq!(
        skill(game, pack, uid, false, "skchr_sharp2_1"),
        (None, None)
    );
}
