use super::*;
use crate::flow::phases::{Boundary, Flow};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn focus_on_a_stand_in_can_end_prep_and_fight() {
    let season = release();
    let gd = season.modes.get("mode_single_20").unwrap();
    let seat = Seat::from_account(0, &json!({"notOwned":["chess_char_3_02_a"]})).unwrap();
    let mut flow =
        Flow::new(Match::new(gd, MatchOptions { seed: 1 }, vec![seat]).unwrap()).unwrap();
    let actions = json!([
        ["pickBondGroup",0], ["infoReady"], ["pickBand","band_evolve"], ["pickDiy",[]],
        ["end"], ["levelUp"], ["end"], ["pickCard",0], ["end"], ["levelUp"], ["end"],
        ["buy",2], ["deploy",2,9,3,"RIGHT"], ["useCommand","aceffect_band_102",{"uid":2}], ["end"]
    ]);
    let mut battles = 0;
    for (i, action) in actions.as_array().unwrap().iter().enumerate() {
        loop {
            match flow.advance().unwrap() {
                Boundary::Battle(_) => {
                    flow.fight(&season.pack).unwrap();
                    battles += 1;
                }
                Boundary::Decision(d) => {
                    assert_eq!(d.id, i as u64 + 1);
                    let gesture;
                    let action = if action[0] == "deploy" {
                        gesture = flow.game.plan_move(d.seat, action).unwrap().action();
                        &gesture
                    } else {
                        action
                    };
                    flow.step(d.id, action).unwrap();
                    break;
                }
                Boundary::Result(_) => panic!("ended before {action}"),
            }
        }
    }
    let Boundary::Battle([field]) = flow.advance().unwrap() else {
        panic!("expected the fifth battle");
    };
    let unit = &field.players()[0]["units"][0];
    assert_eq!(unit["chessId"], "chess_char_3_02_b");
    assert_eq!(unit["standIn"], true);
    let row = season.pack.chess_row(unit).unwrap();
    assert_eq!(row.definition["charId"], "char_612_accast");
    flow.fight(&season.pack).unwrap();
    assert_eq!(battles, 4);
    assert!(matches!(flow.advance().unwrap(), Boundary::Result(_)));
}

fn checked_input(m: &Match, reached: bool) -> Value {
    let player = m.current_battle_input(0, "L", 0, &Default::default(), reached);
    let spec = json!({"kind":"normal","seed":1,"version":Season::VERSION,
        "stageId":"act3autochess_m01","rect":{"r0":9,"r1":12,"c0":0,"c1":10},"players":[player]});
    let input = simcore::spec_check::decode(&spec).unwrap();
    release()
        .pack
        .resolve_input(&input)
        .unwrap_or_else(|e| panic!("{e}: {}", player["units"]));
    player
}

// The promoted unit and the deployed elite use the same loadout.
fn check_pair(m: &mut Match, base: &str, elite: &str) -> usize {
    let normal = chess(m, base);
    let uid = normal.uid;
    let golden = chess(m, elite);
    let bench = [chess(m, base), chess(m, elite)];
    let ps = &mut m.players[0];
    ps.board.clear();
    ps.hand.fill(None);
    ps.board.push((board::tile_key((9, 2)), normal));
    ps.board.push((board::tile_key((9, 3)), golden));
    crate::player::pieces::grant_fielded_tokens(&m.gd, &mut m.state, ps);
    for token in ps.hand.iter_mut().filter_map(Option::take) {
        assert_eq!(token.kind, PieceKind::Token);
        ps.board
            .push((board::tile_key((10, ps.board.len() as i32)), token));
    }
    let tokens = ps.board.len() - 2;
    for (slot, piece) in ps.hand.iter_mut().zip(bench) {
        *slot = Some(piece);
    }
    ps.command = json!({"currentEffectId":"aceffect_band_91"});
    ps.command_marks = vec![json!({"id":1,"uid":uid,"tag":"eff_band22","round":m.state.round})];
    let ordinary = checked_input(m, false);
    assert_eq!(ordinary["bench"][0]["chessId"], base);
    assert_eq!(ordinary["bench"][1]["chessId"], elite);
    let ps = &mut m.players[0];
    ps.command = json!({"currentEffectId":"aceffect_band_102"});
    ps.command_marks[0]["tag"] = json!("eff_band14");
    let promoted = checked_input(m, true);
    let pieces = promoted["units"].as_array().unwrap();
    let upgraded = pieces.iter().find(|u| u["uid"] == uid).unwrap();
    let permanent = pieces
        .iter()
        .find(|u| u["kind"] == "chess" && u["uid"] != uid)
        .unwrap();
    assert_eq!(upgraded["chessId"], elite);
    for key in [
        "skillIndex",
        "moduleId",
        "diy",
        "standIn",
        "potential",
        "cultivate",
    ] {
        assert_eq!(upgraded.get(key), permanent.get(key), "{base} {key}");
    }
    tokens
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn promotions_and_bench_use_the_fielded_loadout_across_the_roster() {
    let gd = season();
    let mut m = game(gd.clone());
    let mut counts = [0; 4];
    for (base, row) in crate::entries(&gd.raw()["chess"]) {
        if row["isGolden"] == true || row["isDiy"] == true {
            continue;
        }
        let elite = gd.golden_id_of(base).unwrap();
        let ps = &mut m.players[0];
        ps.set_loadout(&gd, &Value::Null, &Value::Null).unwrap();
        assert!(ps.set_not_owned(&gd, &json!([])));
        counts[0] += 1;
        counts[3] += check_pair(&mut m, base, &elite);
        if gd.stand_in(base).is_some() {
            assert!(m.players[0].set_not_owned(&gd, &json!([base])));
            counts[1] += 1;
            counts[3] += check_pair(&mut m, base, &elite);
            assert!(m.players[0].set_not_owned(&gd, &json!([])));
        }
        if row["visible"] == false || row["isHidden"] == true {
            continue;
        }
        let golden = gd.chess(&elite).unwrap();
        for skill in crate::array(&row["skills"]) {
            let index = &skill["index"];
            for module in crate::array(&golden["modules"])
                .iter()
                .map(|m| &m["uniEquipId"])
                .chain([&json!("none")])
            {
                let loadout = json!({base:{"skill":index,"module":module}});
                m.players[0]
                    .set_loadout(&gd, &loadout, &Value::Null)
                    .unwrap_or_else(|e| panic!("{loadout}: {e}"));
                counts[2] += 1;
                counts[3] += check_pair(&mut m, base, &elite);
            }
        }
    }
    eprintln!("regular, stand-in, custom, deployed tokens: {counts:?}");
    assert_eq!(&counts[..2], &[144, 67]);
    assert!(counts[2] > 0 && counts[3] > 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn diy_promotions_keep_the_picked_operator_on_board_and_bench() {
    let gd = season();
    let mut m = game(gd.clone());
    let backups = &gd.raw()["backups"];
    let diy = &backups["diy"];
    let mut counts = [0; 3];
    for (base, slot) in crate::entries(&diy["slots"]) {
        let elite = slot["goldenId"].as_str().unwrap();
        let status = crate::gamedata::status_key(&gd.chess(elite).unwrap()["status"]);
        for id in crate::array(&diy["prototypes"][slot["tier"].to_string()]) {
            m.players[0]
                .try_set_diy(&gd, &json!({base:{"charId":id}}))
                .unwrap();
            counts[0] += 1;
            counts[2] += check_pair(&mut m, base, elite);
        }
        for id in crate::array(&diy["ownedPool"]) {
            let form = &backups["units"][id.as_str().unwrap()]["forms"][&status];
            for skill in crate::array(&form["skills"]) {
                for module in crate::array(&form["modules"])
                    .iter()
                    .filter(|m| {
                        !["ISW-", "SO-", "RA-"]
                            .iter()
                            .any(|p| m["typeName"].as_str().unwrap_or("").starts_with(p))
                    })
                    .map(|m| &m["uniEquipId"])
                    .chain([&Value::Null])
                {
                    let picks =
                        json!({base:{"charId":id,"skillIndex":skill["index"],"uniEquipId":module}});
                    m.players[0]
                        .try_set_diy(&gd, &picks)
                        .unwrap_or_else(|e| panic!("{picks}: {e}"));
                    counts[1] += 1;
                    counts[2] += check_pair(&mut m, base, elite);
                }
            }
        }
    }
    eprintln!("DIY prototypes, custom, deployed tokens: {counts:?}");
    assert_eq!(&counts[..2], &[126, 5688]);
    assert!(counts[2] > 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_command_can_assemble_a_mixed_roster() {
    let gd = season();
    let mut m = game(gd.clone());
    let stand = "chess_char_3_02_a";
    let slot = "chess_char_5_diy1_a";
    assert!(m.players[0].set_not_owned(&gd, &json!([stand])));
    m.players[0]
        .try_set_diy(
            &gd,
            &json!({slot:{
                "charId":"char_4152_morphs","skillIndex":2,"uniEquipId":"uniequip_002_morphs"
            }}),
        )
        .unwrap();
    put_board(&mut m, &[stand, slot, "chess_char_1_01_a"]);
    let uid = m.players[0].board[0].1.uid;
    let mut counts = [0; 2];
    for (band, row) in crate::entries(&gd.raw()["bands"]) {
        for skill in crate::array(&row["skills"]) {
            let ps = &mut m.players[0];
            ps.band_id = Some(band.clone());
            ps.command = json!({"currentEffectId":skill["effectId"]});
            ps.command_marks.clear();
            for buff in crate::array(&skill["buffs"]) {
                let tag = &buff["bbStr"]["tag"];
                if tag.is_null() {
                    continue;
                }
                let mut mark = json!({"id":1,"tag":tag,"round":m.state.round});
                match buff["key"].as_str().unwrap() {
                    "skill_mark_char_inst_tag" => mark["uid"] = json!(uid),
                    "skill_mark_pos_grow_use_cnt" => {
                        mark["row"] = json!(9);
                        mark["col"] = json!(2);
                    }
                    "skill_mark_shop_equip_tag" => mark["itemId"] = json!("chess_item_1_03_e_a"),
                    other => panic!("uncovered command mark {other}"),
                }
                ps.command_marks.push(mark);
                counts[1] += 1;
            }
            let input = checked_input(&m, false);
            assert_eq!(input["commandEffectId"], skill["effectId"]);
            counts[0] += 1;
        }
    }
    assert_eq!(counts, [73, 10]);
}
