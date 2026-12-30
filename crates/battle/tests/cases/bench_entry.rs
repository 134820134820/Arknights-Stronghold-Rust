// A bond effect that replaces a fallen member deploys the hand piece itself: its own
// training, skill, DIY operator and equipment, facing the way the fallen operator faced.
use simcore_engine::engine::Cadence;
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Actor, Battle, Buff};
use simcore_model::combat::DamageType;

const BOARD: [&str; 6] = [
    "chess_char_1_04_a", // 野鬃
    "chess_char_2_06_a", // 砾
    "chess_char_3_20_a", // 历阵锐枪芬
    "chess_char_4_13_a", // 玛恩纳
    "chess_char_5_24_a", // 焰尾
    "chess_char_5_11_a", // 薇薇安娜
];

fn unit(uid: usize, id: &str, col: usize) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":id,"row":9,"col":col,"dir":"LEFT","items":[]})
}

pub(crate) fn kazimierz_spec(bench: Value) -> Value {
    let mut spec = crate::base_spec();
    let player = &mut spec["players"][0];
    player["units"] = BOARD
        .iter()
        .enumerate()
        .map(|(i, id)| unit(i + 1, id, i + 3))
        .collect();
    player["contentInfo"] = json!({"handPieces": bench
        .as_array()
        .unwrap()
        .iter()
        .map(|p| json!({"slot":p["idx"],"id":p["chessId"],"bonds":p["bonds"],"position":"MELEE"}))
        .collect::<Vec<_>>()});
    player["bench"] = bench;
    player["bonds"] =
        json!({"kazimierzShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    spec["timeLimit"] = json!(1000);
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"def":0,"maxHp":1e9}}});
    spec
}

pub(crate) fn start(spec: &Value) -> Battle {
    let mut data = crate::resolve(spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(spec, &data).unwrap();
    while foe(&b).is_none() {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    b
}

pub(crate) fn foe(b: &Battle) -> Option<usize> {
    b.actors()
        .iter()
        .position(|a| a.key() == "enemy_1007_slime" && a.alive)
}

/// A fatal hit, once the unit's entrance is over.
pub(crate) fn knock_out(b: &mut Battle, unit: usize) {
    enter_fully(b, unit);
    let enemy = foe(b).unwrap();
    b.deal_damage(unit, crate::support::ordinary_damage(Some(enemy), DamageType::True, 1e8));
    assert_eq!(b.fault(), None);
}

pub(crate) fn joined(b: &Battle, uid: usize) -> Option<usize> {
    b.actors()
        .iter()
        .position(|a| !a.is_enemy() && a.alive && *a.uid() == json!(uid))
}

/// Plays out the entrance of a piece that has just come on.
pub(crate) fn enter_fully(b: &mut Battle, unit: usize) {
    while b.actors()[unit].is_entering() {
        support::step(b).unwrap();
    }
}

fn body(a: &Actor) -> (f64, f64, f64, String) {
    let content = a.unit_content().unwrap();
    let skill = a
        .skill_definition()
        .map(|s| s.id.to_string())
        .unwrap_or_default();
    (
        content.stats.max_hp,
        content.stats.atk,
        content.stats.def,
        skill,
    )
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_kazimierz_replacement_is_the_players_own_piece() {
    let picks = [
        // Own potential, training, skill and equipment.
        json!({"uid":9,"kind":"chess","chessId":"chess_char_3_12_a","items":["chess_item_1_02_e_a"],
            "potential":1,"cultivate":3,"skillIndex":0}),
        // A stand-in body.
        json!({"uid":9,"kind":"chess","chessId":"chess_char_3_12_a","items":[],"standIn":true}),
        // A DIY slot is bound to the operator the player picked.
        json!({"uid":9,"kind":"chess","chessId":"chess_char_5_diy1_a","items":[],
            "diy":{"charId":"char_112_siege","skillIndex":2},"potential":2,"cultivate":2}),
    ];
    for pick in picks {
        let mut bench = pick.clone();
        bench["idx"] = json!(4);
        bench["bonds"] = json!(["kazimierzShip"]);
        let mut b = start(&kazimierz_spec(json!([bench])));
        knock_out(&mut b, 1);
        let unit = joined(&b, 9).unwrap_or_else(|| panic!("no replacement for {pick}"));

        let mut spec = kazimierz_spec(json!([]));
        let mut placed = pick.clone();
        for (key, value) in [("row", json!(9)), ("col", json!(4)), ("dir", json!("LEFT"))] {
            placed[key] = value;
        }
        spec["players"][0]["units"][1] = placed;
        let placed = start(&spec);

        assert_eq!(body(&b.actors()[unit]), body(&placed.actors()[1]), "{pick}");
        assert_eq!(b.actors()[unit].tile(), (9, 4));
        assert_eq!(b.dump()["actors"][unit]["dir"], "LEFT", "{pick}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hand_piece_joins_once_and_only_where_it_may_stand() {
    let piece = |uid, idx, id| {
        json!({"uid":uid,"kind":"chess","chessId":id,"items":[],"idx":idx,
        "bonds":["kazimierzShip"]})
    };
    let spec = kazimierz_spec(json!([
        piece(8, 0, "chess_char_3_12_a"),
        piece(9, 5, "chess_char_6_05_a"),
    ]));
    let mut b = start(&spec);
    knock_out(&mut b, 1);
    assert!(joined(&b, 9).is_some() && joined(&b, 8).is_none());
    knock_out(&mut b, 0);
    assert!(joined(&b, 9).is_some() && joined(&b, 8).is_some());

    let mut data = crate::resolve(&spec);
    // High ground only: a melee piece cannot take over there.
    data["cells"] = json!(vec![87 & !4; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while foe(&b).is_none() {
        support::step(&mut b).unwrap();
    }
    knock_out(&mut b, 1);
    assert!(joined(&b, 9).is_none() && joined(&b, 8).is_none());
}

const SWITCHER: &str = "chess_char_3_20_a"; // 历阵锐枪芬: on its fall a kazimierzShip bench piece takes over

/// Two plain pieces and the switcher; `piece` either stands on the board or waits on the bench.
fn switcher_spec(piece: &str, benched: bool, bonds: &[&str]) -> Value {
    let mut spec = kazimierz_spec(json!([]));
    let player = &mut spec["players"][0];
    let mut units = vec![
        unit(1, "chess_char_2_12_a", 3), // 坚守
        unit(2, "chess_char_1_08_a", 5),
        unit(3, SWITCHER, 7),
    ];
    if benched {
        player["bench"] = json!([{"uid":9,"kind":"chess","chessId":piece,"items":[],"idx":0,
            "bonds":["kazimierzShip"]}]);
    } else {
        units[2] = unit(9, piece, 7);
    }
    player["units"] = json!(units);
    player["bonds"] = bonds
        .iter()
        .map(|bond| {
            (
                (*bond).to_owned(),
                json!({"active":true,"tier":2,"count":6,"layers":10}),
            )
        })
        .collect();
    spec
}

fn enter(piece: &str, bonds: &[&str]) -> (Battle, usize) {
    let mut b = start(&switcher_spec(piece, true, bonds));
    knock_out(&mut b, 2);
    let unit = joined(&b, 9).unwrap_or_else(|| panic!("{piece} did not join"));
    (b, unit)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hand_piece_takes_the_same_bond_buffs_as_an_opening_operator() {
    const BONDS: &[&str] = &[
        "yanShip",
        "sargonShip",
        "victoriaShip",
        "kjeragShip",
        "egirShip",
        "siracusaShip",
        "kazimierzShip",
        "ursusShip",
        "iberiaShip",
        "lethaniaShip",
        "preciShip",
        "swiftShip",
        "skillfulShip",
        "steadShip",
        "deputShip",
        "raidShip",
        "indomShip",
        "emptyShip",
        "soloShip",
        "suntShip",
        "docShip",
        "arcaneShip",
    ];
    fn bond_buffs(b: &Battle, unit: usize) -> Vec<String> {
        let mut buffs: Vec<_> = b.actors()[unit]
            .buffs()
            .iter()
            // A fall may summon a Lethania chorus, whose aura is not part of joining.
            .filter(|buff| buff.key.starts_with("bond:") && buff.key != "bond:lethania:aura")
            .map(|buff| {
                format!(
                    "{} {}",
                    buff.key.trim_end_matches(|c: char| c.is_ascii_digit()), // the source actor
                    buff.mods()
                )
            })
            .collect();
        buffs.sort();
        buffs
    }
    let units = support::pack().effects()["units"].as_object().unwrap();
    for bond in BONDS {
        let Some((piece, _)) = units.iter().find(|(id, row)| {
            id.ends_with("_a")
                && row["position"].is_string()
                && row["synergies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == bond)
        }) else {
            continue;
        };
        // An active bond always has members in the opening roster.
        let field = |benched| {
            let mut spec = switcher_spec(piece, benched, BONDS);
            spec["players"][0]["units"][1] = unit(2, piece, 5);
            start(&spec)
        };
        let opening = field(false);
        let mut late = field(true);
        knock_out(&mut late, 2);
        // A fall that 不屈 answers brings the operator itself back; its mark waits for the next one.
        while joined(&late, 9).is_none() {
            assert!(late.actors()[2].has_reborn_card(), "{bond} {piece}");
            while !late.actors()[2].alive {
                support::step(&mut late).unwrap();
            }
            knock_out(&mut late, 2);
        }
        let unit = joined(&late, 9).unwrap();
        for _ in 0..10 {
            support::step(&mut late).unwrap(); // Auras reach it on their next poll.
        }
        assert_eq!(
            bond_buffs(&late, unit),
            bond_buffs(&opening, 2),
            "{bond} {piece}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_kazimierz_replacement_fights_as_a_member() {
    let piece = |uid, idx, id| {
        json!({"uid":uid,"kind":"chess","chessId":id,"items":[],"idx":idx,
        "bonds":["kazimierzShip"]})
    };
    let mut b = start(&kazimierz_spec(json!([
        piece(8, 0, "chess_char_3_12_a"),
        piece(9, 5, "chess_char_6_05_a"),
    ])));
    knock_out(&mut b, 1);
    let unit = joined(&b, 9).unwrap();
    let buff = b.actors()[unit]
        .buffs()
        .iter()
        .find(|buff| buff.key == "bond:kazimierz");
    assert_eq!(buff.unwrap().mods()["atkPct"], 0.5);

    let enemy = foe(&b).unwrap();
    let before = b.actors()[enemy].hp();
    b.deal_damage(enemy, crate::support::ordinary_damage(Some(unit), DamageType::True, 100.));
    let dealt = before - b.actors()[enemy].hp();
    let expected = 100. + 0.55 * b.actors()[unit].attack();
    assert!((dealt - expected).abs() < 1., "{dealt} vs {expected}");

    // The replacement's own fall brings the next piece.
    knock_out(&mut b, unit);
    assert!(joined(&b, 8).is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_steadfast_replacement_shares_damage_and_answers_hits() {
    let mut b = start(&switcher_spec("chess_char_1_06_a", true, &["steadShip"]));
    let enemy = foe(&b).unwrap();
    // The other member survives its share of this fall.
    let fatal = b.actors()[2].max_hp() * 1.7;
    b.deal_damage(2, crate::support::ordinary_damage(Some(enemy), DamageType::True, fatal));
    let unit = joined(&b, 9).unwrap();
    enter_fully(&mut b, unit);
    let lost = |b: &Battle, i: usize| b.actors()[i].max_hp() - b.actors()[i].hp();
    let before = (lost(&b, 0), lost(&b, unit));
    b.deal_damage(1, crate::support::ordinary_damage(Some(enemy), DamageType::True, 100.));
    let shared = (lost(&b, 0) - before.0, lost(&b, unit) - before.1);
    assert!(
        shared.0 > 0. && (shared.0 - shared.1).abs() < 1e-6,
        "{shared:?}"
    );

    let hp = b.actors()[enemy].hp();
    b.deal_damage(unit, crate::support::ordinary_damage(Some(enemy), DamageType::True, 10.));
    assert!(b.actors()[enemy].hp() < hp, "no thorns");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_arcane_replacement_adds_arts_damage() {
    let (mut b, unit) = enter("chess_char_5_11_a", &["arcaneShip"]);
    let enemy = foe(&b).unwrap();
    let before = b.actors()[enemy].hp();
    b.deal_damage(enemy, crate::support::ordinary_damage(Some(unit), DamageType::True, 100.));
    assert!(before - b.actors()[enemy].hp() > 101.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_minos_talent_works_from_the_bench_and_only_for_its_own_player() {
    let hit = |b: &mut Battle| {
        let enemy = foe(b).unwrap();
        // Same health ratio as the attacker: the talent asks for no more than its own.
        let before = b.actors()[enemy].hp();
        b.deal_damage(enemy, crate::support::ordinary_damage(Some(1), DamageType::True, 1000.));
        before - b.actors()[enemy].hp()
    };
    let mut spec = switcher_spec("chess_char_1_10_a", true, &[]);
    spec["players"][0]["units"][1] = unit(2, "chess_char_2_21_a", 5); // 铸铁
    let mut b = start(&spec);
    let alone = hit(&mut b);
    knock_out(&mut b, 2);
    assert!(joined(&b, 9).is_some());
    assert!(hit(&mut b) > alone * 1.05);
}

fn hand(uid: usize, idx: usize, id: &str, bonds: &[&str]) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":id,"items":[],"idx":idx,"bonds":bonds})
}

/// Six Kazimierz or second-direction Egir members with one 调和 piece in the hand.
fn harmony_spec(bond: &str, harmony: bool) -> Value {
    let mut spec = kazimierz_spec(json!([hand(9, 0, "chess_char_1_12_a", &["maniShip"])]));
    let player = &mut spec["players"][0];
    player["bonds"] = json!({bond: {"active": true, "tier": 2, "count": 6, "layers": 0},
        "maniShip": {"active": harmony, "tier": i64::from(harmony), "count": 1, "layers": 0}});
    if bond == "egirShip" {
        player["bondEffectOverrides"] = json!({"bondeffect_egir": "bondeffect_egir_2"});
        // Apart, so that the opening devour finds nobody in front.
        player["units"] = json!([
            unit(1, "chess_char_1_03_a", 3),
            unit(2, "chess_char_1_03_a", 5),
            unit(3, "chess_char_1_03_a", 7),
        ]);
    }
    spec
}

// With 调和 active, a 调和 chess passes for every core bond asked of the hand.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_active_harmony_piece_answers_for_any_core_bond() {
    for bond in ["kazimierzShip", "egirShip"] {
        for harmony in [true, false] {
            let mut b = start(&harmony_spec(bond, harmony));
            knock_out(&mut b, 0);
            assert_eq!(joined(&b, 9).is_some(), harmony, "{bond}");
        }
    }
    // 锐枪芬 asks for kazimierzShip or raidShip.
    let mut spec = switcher_spec("chess_char_1_12_a", true, &["maniShip"]);
    spec["players"][0]["bench"][0]["bonds"] = json!(["maniShip"]);
    let mut b = start(&spec);
    knock_out(&mut b, 2);
    assert!(joined(&b, 9).is_some());
    // 突袭 alone is not a core bond.
    let mut b = start(&spec);
    b.mark_bench_switch(0, &["raidShip".into()]);
    knock_out(&mut b, 0);
    assert!(joined(&b, 9).is_none());
}

// The six-member bond and 耀骑士临光's own trait mark the same fall; it brings one chess, the rightmost that either
// asks for.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_rules_on_one_fall_bring_the_rightmost_piece_either_accepts() {
    let mut spec = kazimierz_spec(json!([
        hand(8, 0, "chess_char_3_12_a", &["kazimierzShip"]),
        hand(9, 3, "chess_char_1_12_a", &["raidShip"]),
    ]));
    spec["players"][0]["units"][2] = unit(3, "chess_char_6_05_a", 5);
    let mut b = start(&spec);
    knock_out(&mut b, 2);
    assert!(joined(&b, 9).is_some() && joined(&b, 8).is_none());
}

pub(crate) fn wait(b: &mut Battle, seconds: f64) {
    // The slime stays where it is, or the battle would end with it.
    let mut hold = Buff::new("test:hold", Value::Null);
    hold.flags = json!({"noMove": true});
    let enemy = foe(b).unwrap();
    b.actor_mut(enemy).put(hold);
    let until = b.time() + seconds;
    while b.time() < until {
        let before = b.time();
        support::step(b).unwrap();
        assert!(b.time() > before, "the battle is over at {before}");
    }
    assert_eq!(b.fault(), None);
}

/// Long enough for any card of these tests to be ready again.
pub(crate) const REDEPLOYED: f64 = 90.;

// The replaced card goes into the freed hand slot, where its redeploy timer runs down; ready again, it is a
// candidate like any other. There is no limit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_switched_out_operator_comes_back_from_the_hand_once_its_cooldown_is_over() {
    let spec = kazimierz_spec(json!([hand(9, 0, "chess_char_1_12_a", &["kazimierzShip"])]));
    let mut b = start(&spec);
    let (hp, sp) = (b.actors()[0].max_hp(), b.actors()[0].skill_point_ratio());
    knock_out(&mut b, 0);
    let newcomer = joined(&b, 9).unwrap();
    assert!(!b.actors()[0].is_waiting_operator());

    // Its card is still on cooldown: nobody takes over from 砾, who waits on her own tile.
    knock_out(&mut b, 1);
    assert!(joined(&b, 1).is_none() && b.actors()[1].is_waiting_operator());
    wait(&mut b, REDEPLOYED);
    assert!(b.actors()[1].alive);
    assert!(!b.actors()[0].alive, "a card in the hand does not redeploy");

    // Ready again: it enters on whichever tile falls next, whole and with its initial SP.
    knock_out(&mut b, 1);
    let back = &b.actors()[0];
    assert!(back.alive && !b.actors()[1].is_waiting_operator());
    assert!(back.is_entering(), "it plays its entrance again");
    assert_eq!((back.tile(), back.home_tile()), ((9, 4), (9, 4)));
    assert_eq!(back.hp(), hp);
    assert!(back.skill_point_ratio() <= sp);
    assert_eq!(back.direction(), "LEFT");

    // 砾 took the slot in turn. From here two cards trade the tile for as long as they fall.
    for round in 0..4 {
        wait(&mut b, REDEPLOYED);
        let (out, into) = if round % 2 == 0 { (0, 1) } else { (1, 0) };
        knock_out(&mut b, out);
        assert!(b.actors()[into].alive && !b.actors()[out].alive, "{round}");
        assert_eq!(b.actors()[into].home_tile(), (9, 4));
    }
    assert_eq!(b.actors()[newcomer].home_tile(), (9, 3));
}

// The departing card takes the replacement’s hand slot.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_replacement_redeploys_after_the_cards_already_on_the_board() {
    let spec = kazimierz_spec(json!([hand(9, 0, "chess_char_3_12_a", &["kazimierzShip"])]));
    let mut b = start(&spec);
    knock_out(&mut b, 0);
    let replacement = joined(&b, 9).unwrap();
    knock_out(&mut b, replacement);
    knock_out(&mut b, 1);
    let now = b.time();
    for i in [0, replacement, 1] {
        b.actor_mut(i).scale_redeployment_delay(now, 0.);
    }
    while !b.actors()[1].alive && !b.actors()[replacement].alive {
        support::step(&mut b).unwrap();
        assert!(b.result.is_none() && b.time() < now + 1.);
    }
    assert!(b.actors()[1].alive, "the original board card redeploys first");
    assert!(!b.actors()[replacement].alive);
    wait(&mut b, 1.);
    assert_eq!(joined(&b, 9), Some(replacement));
    assert_eq!(b.actors()[replacement].tile(), (9, 3));
    assert!(!b.actors()[0].alive);
    assert_eq!(b.bench_uids(0), [json!(1)]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_switched_out_operator_keeps_the_slot_it_was_given() {
    let mut b = start(&kazimierz_spec(json!([
        hand(8, 1, "chess_char_3_12_a", &["kazimierzShip"]),
        hand(9, 4, "chess_char_3_12_a", &["kazimierzShip"]),
    ])));
    knock_out(&mut b, 0);
    let nine = joined(&b, 9).unwrap();
    // Slot 4 holds a card on cooldown: the search goes on to slot 1.
    knock_out(&mut b, nine);
    assert!(joined(&b, 8).is_some());
    wait(&mut b, REDEPLOYED);
    // Slot 4 is 野鬃, slot 1 is the first newcomer; both are ready.
    knock_out(&mut b, 1);
    assert!(b.actors()[0].alive && !b.actors()[nine].alive);
    knock_out(&mut b, 2);
    assert!(b.actors()[nine].alive);
    assert_eq!(b.actors()[nine].home_tile(), (9, 5));
}

// The returning card is judged by its own bonds, whatever rule sent it to the hand.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_switched_out_operator_answers_only_for_its_own_bonds() {
    let (mut b, _) = enter("chess_char_1_12_a", &[]);
    for (bond, returns) in [("raidShip", false), ("visiShip", true)] {
        wait(&mut b, REDEPLOYED);
        assert!(b.actors()[0].alive);
        b.mark_bench_switch(0, &[bond.into()]);
        knock_out(&mut b, 0);
        assert_eq!(b.actors()[2].alive, returns, "{bond}");
    }
}

// 历阵锐枪芬's fall takes 30% off the cards waiting in the hand as it is, a switched-out one included.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hand_cooldown_cut_reaches_an_operator_that_was_switched_out() {
    for cut in [true, false] {
        let mut b = start(&kazimierz_spec(json!([hand(
            9,
            0,
            "chess_char_1_12_a",
            &["kazimierzShip"]
        )])));
        let respawn = b.actors()[0].unit_content().unwrap().stats.respawn_time;
        knock_out(&mut b, 0);
        if cut {
            knock_out(&mut b, 2);
        }
        wait(&mut b, 0.8 * respawn);
        knock_out(&mut b, 1);
        assert_eq!(b.actors()[0].alive, cut);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_result_tells_how_long_a_downed_operator_has_waited() {
    let mut b = start(&kazimierz_spec(json!([])));
    let respawn = b.actors()[0].unit_content().unwrap().stats.respawn_time;
    knock_out(&mut b, 0);
    wait(&mut b, 0.25 * respawn);
    b.force_end("end");
    let result = b.result.as_ref().unwrap();
    let seat = result["perPlayer"].as_object().unwrap().values().next().unwrap();
    let ends = &seat["unitsEnd"];
    let progress = ends[0]["respawnProgress"].as_f64().unwrap();
    assert!((progress - 0.25).abs() < 0.01, "{progress}");
    assert!(ends[1].get("respawnProgress").is_none());
}

fn devoured(b: &Battle, unit: usize) -> (f64, f64) {
    let buffs = b.actors()[unit].buffs();
    let mark = buffs.iter().find(|buff| buff.key == "bond:egir:devour");
    let sum = |key: &str| mark.map_or(0., |mark| mark.mods()[key].as_f64().unwrap_or(0.));
    (sum("atkFinal"), sum("blockCnt"))
}

// Each Egir member calls the hand once, and what it had devoured is added to the replacement's own share.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_egir_member_hands_what_it_devoured_to_its_replacement_on_its_first_fall_only() {
    let mut spec = harmony_spec("egirShip", false);
    let player = &mut spec["players"][0];
    player["bench"] = json!([hand(9, 0, "chess_char_1_03_a", &["egirShip"])]);
    // 1 faces 4 and devours it; 2 and 3 stand alone.
    for (at, col) in [4, 6, 8].into_iter().enumerate() {
        player["units"][at]["col"] = json!(col);
    }
    let prey = unit(4, "chess_char_1_12_a", 3);
    player["units"].as_array_mut().unwrap().push(prey);
    let mut b = start(&spec);
    let share = devoured(&b, 0);
    assert!(share.0 > 0. && share.1 > 0.);
    assert_eq!(devoured(&b, 1), (0., 0.));

    knock_out(&mut b, 0);
    let nine = joined(&b, 9).unwrap();
    assert_eq!(devoured(&b, nine), share);

    // The replacement's own first fall calls 1 back, who adds the share to the one it already had.
    wait(&mut b, REDEPLOYED);
    knock_out(&mut b, nine);
    assert!(b.actors()[0].alive);
    assert_eq!(devoured(&b, 0), (2. * share.0, 2. * share.1));

    // Its second fall leaves the ready chess in the hand; another member's first fall still calls it.
    wait(&mut b, REDEPLOYED);
    knock_out(&mut b, 0);
    assert!(b.actors()[0].is_waiting_operator() && !b.actors()[nine].alive);
    knock_out(&mut b, 1);
    assert!(b.actors()[nine].alive);
}

fn fall(b: &mut Battle, unit: usize) {
    enter_fully(b, unit);
    b.deal_damage(
        unit,
        crate::support::sourceless_damage(DamageType::True, 1e8, None, None),
    );
    assert_eq!(b.fault(), None);
}

// Only the fallen member has to be a ground operator. The rightmost Kazimierz piece comes on, 远牙 included, wherever the
// stage lets it stand.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_ranged_kazimierz_piece_takes_over_from_a_ground_operator() {
    let spec = kazimierz_spec(json!([
        hand(8, 0, "chess_char_3_12_a", &["kazimierzShip"]),
        hand(9, 5, "chess_char_4_12_a", &["kazimierzShip"]), // 远牙
    ]));
    // The stage's own tiles.
    let mut b = support::build(&spec, &crate::resolve(&spec)).unwrap();
    while foe(&b).is_none() {
        support::step(&mut b).unwrap();
    }
    fall(&mut b, 1);
    let unit = joined(&b, 9).expect("远牙 did not join");
    assert!(joined(&b, 8).is_none());
    assert_eq!(b.actors()[unit].tile(), (9, 4));
    assert_eq!(b.actors()[unit].direction(), "LEFT");
}

// A replacement keeps the direction of the one it replaces. The right half of the leader field is mirrored, so an
// operator placed facing RIGHT faces LEFT there, and so does whoever takes over from it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_replacement_faces_as_the_fallen_operator_did_on_the_right_half_of_the_leader_field() {
    for bond in ["kazimierzShip", "egirShip"] {
        for (placed, facing) in [("RIGHT", "LEFT"), ("LEFT", "RIGHT"), ("UP", "UP")] {
            let mut spec = if bond == "egirShip" {
                harmony_spec(bond, false)
            } else {
                kazimierz_spec(json!([]))
            };
            let piece = if bond == "egirShip" {
                "chess_char_1_03_a"
            } else {
                "chess_char_3_12_a"
            };
            let player = &mut spec["players"][0];
            player["bench"] = json!([hand(9, 0, piece, &[bond])]);
            player["side"] = json!("R");
            player["units"][1]["dir"] = json!(placed);
            spec["kind"] = json!("boss");
            spec["fieldId"] = json!("b1");
            spec["round"] = json!(14);
            spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
            spec["waveId"] = json!("act3autochess_h07_10");
            spec["bossId"] = json!("boss_13");
            spec["boss"] = json!({"poolHp":1e9,"poolMax":1e9});
            spec["spawns"] = json!([]);
            spec["routes"] = json!([]);
            let mut b = support::build(&spec, &crate::resolve(&spec)).unwrap();
            while !b.actors()[1].alive {
                support::step(&mut b).unwrap();
            }
            let tile = b.actors()[1].tile();
            assert!(tile.1 > 10, "{tile:?}");
            fall(&mut b, 1);
            let unit = joined(&b, 9).unwrap_or_else(|| panic!("{bond} {placed}"));
            assert_eq!(b.actors()[unit].tile(), tile);
            assert_eq!(b.actors()[unit].direction(), facing, "{bond} {placed}");
        }
    }
}

// The bond calls the hand three times a battle, however many members fall for the first time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_egir_bond_calls_the_hand_three_times_a_battle() {
    let mut spec = harmony_spec("egirShip", false);
    let player = &mut spec["players"][0];
    let fourth = unit(4, "chess_char_1_03_a", 9);
    player["units"].as_array_mut().unwrap().push(fourth);
    player["bench"] = (0..4)
        .map(|i| hand(10 + i, i, "chess_char_1_03_a", &["egirShip"]))
        .collect();
    let mut b = start(&spec);
    for i in 0..4 {
        knock_out(&mut b, i);
        assert_eq!(joined(&b, 13 - i).is_some(), i < 3, "fall {i}");
    }
    assert!(b.actors()[3].is_waiting_operator());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn steadfast_share_classification() {
    use simcore_engine::engine::{AttackType, DamageEvent, DamagePath};
    #[derive(Debug, Default)]
    struct Shares(Vec<AttackType>);
    let mut b = start(&switcher_spec("chess_char_1_06_a", true, &["steadShip"]));
    let enemy = foe(&b).unwrap();
    b.actor_mut(0).put(Buff::new("test:res", json!({"resFlat": 60.})));
    b.hooks_mut().on_damage_output.on(0, false, |b, j, hit, damage| {
        if hit.tags.contains(&"bond:stead:share") {
            assert!(b.actors()[j].defenses().1 > 0.);
            assert!((*damage - hit.amount).abs() < 1e-7, "a share must not pay RES twice");
        }
    });
    b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
        if hit.tags.contains(&"bond:stead:share") {
            assert_eq!(hit.path, DamagePath::NotApplicable);
            assert_eq!(hit.kind, DamageType::Arts);
            b.content_mut().get_or_default::<Shares>().0.push(hit.attack_type);
        }
    });
    for ty in [AttackType::Buff, AttackType::Splash, AttackType::Normal] {
        let hit = DamageEvent::classified(
            Some(enemy), DamageType::Arts, 100., DamagePath::Ranged, ty,
        );
        b.deal_damage(1, hit);
        let shares = &mut b.content_mut().get_or_default::<Shares>().0;
        assert!(!shares.is_empty());
        assert!(shares.drain(..).all(|t| t == ty));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn admission_is_bound_to_both_deployments() {
    use simcore_engine::engine::DeathReason;
    for returning in [1, 0] {
        let mut b = start(&kazimierz_spec(json!([])));
        enter_fully(&mut b, 1);
        enter_fully(&mut b, 0);
        assert_eq!(b.aura_members(0, "probe", |_, j| j == 1, |_, _| true), [1]);
        assert!(b.in_aura(0, "probe", 1));
        b.retreat(returning, DeathReason::Raid, false, false);
        assert!(b.redeploy_operator(returning, None, None));
        assert!(!b.in_aura(0, "probe", 1));
        assert!(b.aura_members(0, "probe", |_, j| j == 1, |_, _| false).is_empty());
        assert_eq!(b.aura_members(0, "probe", |_, j| j == 1, |_, _| true), [1]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pulses_restart_on_return_but_ground_effects_keep_their_own_clock() {
    use simcore_engine::engine::{ContactClocks, DeathReason};
    for returning in [0, 1, 2] {
        let mut b = start(&kazimierz_spec(json!([])));
        enter_fully(&mut b, returning);
        let mut ground = ContactClocks::default();
        let c = Cadence::immediate(1.);
        let now = b.time();
        let pair = [(1, 2)];
        assert_eq!(ground.due(&b, &[2], c), [2]);
        assert_eq!(b.pulse_aura(0, "probe", now, Some(&pair), |_| c), pair);
        assert!(b.pulse_aura(0, "probe", now, Some(&pair), |_| c).is_empty());
        b.retreat(returning, DeathReason::Raid, false, false);
        assert!(b.redeploy_operator(returning, None, None));
        assert_eq!(ground.due(&b, &[2], c).len(), usize::from(returning == 2));
        assert!(b.next_pulse(0, "probe").is_infinite());
        assert_eq!(b.pulse_aura(0, "probe", now, Some(&pair), |_| c), pair);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn halo_starts_its_clock_on_bench_entry() {
    let mut spec = kazimierz_spec(
        json!([{"uid":9,"kind":"chess","chessId":"chess_char_2_22_a","items":[],"idx":4,"bonds":["kazimierzShip"]}]),
    );
    spec["spawns"]
        .as_array_mut()
        .unwrap()
        .push(json!({"time":60,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}));
    let mut b = start(&spec);
    knock_out(&mut b, 1);
    let i = joined(&b, 9).unwrap();
    assert!(!b.in_initial_roster(i));
    let end = b.time() + 23.;
    for _ in 0..900 {
        if b.time() >= end {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert!(b.time() >= end, "stopped at {}", b.time());
    assert!(b.actors()[i].alive);
    spec["players"][0]["bench"] = json!([]);
    spec["players"][0]["contentInfo"]["handPieces"] = json!([]);
    spec["players"][0]["units"][1]["chessId"] = json!("chess_char_2_22_a");
    let mut control = start(&spec);
    for _ in 0..900 {
        if control.time() >= end {
            break;
        }
        support::step(&mut control).unwrap();
    }
    assert!(control.actors()[1].buff("halo:stack").is_some(), "control");
    assert!(b.actors()[i].buff("halo:stack").is_some(), "bench");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn late_front_mark_works_until_the_marker_leaves() {
    use simcore_engine::engine::{DeathReason, FRONT};
    let mut spec = kazimierz_spec(json!([hand(9, 0, "chess_char_2_08_a", &["kazimierzShip"])]));
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_2_08_a");
    let mut b = start(&spec);
    knock_out(&mut b, 1);
    let i = joined(&b, 9).unwrap();
    enter_fully(&mut b, i);
    let j = foe(&b).unwrap();
    let damage = |b: &mut Battle| b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
    b.aura_members(0, FRONT, |_, _| false, |_, _| false);
    b.aura_members(i, FRONT, |_, _| false, |_, _| false);
    let base = damage(&mut b);
    assert!(base > 0.);
    b.aura_members(i, FRONT, |_, k| j == k, |_, _| true);
    assert_eq!(damage(&mut b), 1.5 * base);
    b.retreat(i, DeathReason::Raid, false, false);
    assert_eq!(damage(&mut b), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn first_victoria_lender_can_arrive_from_the_bench() {
    use simcore_engine::engine::{Attr, DeathReason};
    let mut arrival = hand(9, 0, "chess_char_1_05_a", &["kazimierzShip"]);
    arrival["items"] = json!(["chess_item_2_04_e_a"]);
    let mut spec = kazimierz_spec(json!([arrival]));
    let player = &mut spec["players"][0];
    player["bonds"]["victoriaShip"] = json!({"active": true, "tier": 2, "count": 6, "layers": 0});
    player["bondEffectOverrides"]["bondeffect_victoria"] = json!("bondeffect_victoria_2");
    let mut b = start(&spec);
    knock_out(&mut b, 1);
    let lender = joined(&b, 9).unwrap();
    enter_fully(&mut b, lender);
    let speed = |b: &Battle| b.actors()[0].add(Attr::SpRecoveryFlat);
    let base = speed(&b);
    for round in 0..2 {
        if round > 0 {
            assert!(b.redeploy_operator(lender, None, None));
            enter_fully(&mut b, lender);
        }
        crate::trait_field::cast_when_able(&mut b, lender);
        assert!((speed(&b) - base - 0.15).abs() < 1e-6);
        b.retreat(lender, DeathReason::Raid, false, false);
        assert_eq!(speed(&b), base);
    }
}
