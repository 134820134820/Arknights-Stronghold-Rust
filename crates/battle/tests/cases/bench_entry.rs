// A bond effect that replaces a fallen member deploys the hand piece itself: its own
// training, skill, DIY operator and equipment, facing the way the fallen operator faced.
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Actor, Battle, DamageEvent};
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

pub(crate) fn knock_out(b: &mut Battle, unit: usize) {
    let enemy = foe(b).unwrap();
    b.deal_damage(unit, DamageEvent::new(Some(enemy), DamageType::True, 1e8));
    assert_eq!(b.fault(), None);
}

pub(crate) fn joined(b: &Battle, uid: usize) -> Option<usize> {
    b.actors()
        .iter()
        .position(|a| !a.is_enemy() && a.alive && *a.uid() == json!(uid))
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
    b.deal_damage(enemy, DamageEvent::new(Some(unit), DamageType::True, 100.));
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
    b.deal_damage(2, DamageEvent::new(Some(enemy), DamageType::True, fatal));
    let unit = joined(&b, 9).unwrap();
    let lost = |b: &Battle, i: usize| b.actors()[i].max_hp() - b.actors()[i].hp();
    let before = (lost(&b, 0), lost(&b, unit));
    b.deal_damage(1, DamageEvent::new(Some(enemy), DamageType::True, 100.));
    let shared = (lost(&b, 0) - before.0, lost(&b, unit) - before.1);
    assert!(
        shared.0 > 0. && (shared.0 - shared.1).abs() < 1e-6,
        "{shared:?}"
    );

    let hp = b.actors()[enemy].hp();
    b.deal_damage(unit, DamageEvent::new(Some(enemy), DamageType::True, 10.));
    assert!(b.actors()[enemy].hp() < hp, "no thorns");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_arcane_replacement_adds_arts_damage() {
    let (mut b, unit) = enter("chess_char_5_11_a", &["arcaneShip"]);
    let enemy = foe(&b).unwrap();
    let before = b.actors()[enemy].hp();
    b.deal_damage(enemy, DamageEvent::new(Some(unit), DamageType::True, 100.));
    assert!(before - b.actors()[enemy].hp() > 101.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_minos_talent_works_from_the_bench_and_only_for_its_own_player() {
    let hit = |b: &mut Battle| {
        let enemy = foe(b).unwrap();
        // Same health ratio as the attacker: the talent asks for no more than its own.
        let before = b.actors()[enemy].hp();
        b.deal_damage(enemy, DamageEvent::new(Some(1), DamageType::True, 1000.));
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
