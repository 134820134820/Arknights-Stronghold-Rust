// Items, strategies, choices and bond milestones: a character takes them as it lands. The opening roster, a
// piece that joins from the hand and a unit preset on the map all go through the same grant.
use super::band_map_effects::{MEDIC, MEDICAL, TOUCH, built, field, player as medic_player};
use super::bench_entry::{REDEPLOYED, enter_fully, joined, kazimierz_spec, knock_out, start, wait};
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;
use std::collections::BTreeMap;

const SWITCHER: &str = "chess_char_3_20_a"; // 历阵锐枪芬: on its fall a kazimierzShip bench piece takes over
const ELITE_SWITCHER: &str = "chess_char_3_20_b";
const PIECE: &str = "chess_char_2_06_a"; // 砾
const ELITE: &str = "chess_char_2_06_b";

/// `piece` (uid 9) stands beside two plain pieces from the start, or waits on the bench for the third one's fall.
fn spec(piece: &str, items: &[&str], benched: bool, change: impl Fn(&mut Value)) -> Value {
    let mut spec = kazimierz_spec(json!([]));
    let unit = |uid: usize, id: &str, col: usize, items: &[&str]| {
        json!({"uid":uid,"kind":"chess","chessId":id,"row":9,"col":col,"dir":"LEFT","items":items})
    };
    let side = &mut spec["players"][0];
    side["bonds"] = json!({});
    let mut units = vec![unit(1, "chess_char_2_12_a", 3, &[]), unit(2, "chess_char_1_08_a", 5, &[])];
    if benched {
        // An elite takes an elite's place, so 以己之长 counts one for both.
        let switcher = if piece == ELITE { ELITE_SWITCHER } else { SWITCHER };
        units.push(unit(3, switcher, 7, &[]));
        side["bench"] = json!([{"uid":9,"kind":"chess","chessId":piece,"items":items,"idx":0,
            "bonds":["kazimierzShip"]}]);
    } else {
        units.push(unit(9, piece, 7, items));
    }
    side["units"] = json!(units);
    change(side);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(400);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(20);
    spec
}

/// The unit's battle and index, `after` seconds from its landing.
fn landed(spec: &Value, benched: bool, after: f64) -> (Battle, usize) {
    let mut b = start(spec);
    if benched {
        knock_out(&mut b, 2);
    }
    let unit = joined(&b, 9).expect("the piece is on the field");
    while b.time() < b.actors()[unit].deployed_at() + after - 1e-6 {
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.fault(), None);
    (b, unit)
}

/// Every panel value and buff of a unit. The source's actor number is not part of a buff's identity.
fn panel(b: &Battle, unit: usize) -> BTreeMap<String, String> {
    let dump = &b.dump()["actors"][unit];
    let mut out: BTreeMap<_, _> = dump["computed"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| (key.clone(), value.to_string()))
        .collect();
    out.insert("spCost".into(), format!("{:?}", b.actors()[unit].current_sp_cost()));
    for buff in dump["buffs"].as_array().unwrap() {
        let key = buff["key"].as_str().unwrap().replace(&format!("#{}:", unit + 1), "#self:");
        // A second buff of the same key shows as a second value.
        *out.entry(key).or_default() += &format!("{} {};", buff["mods"], buff["flags"]);
    }
    out
}

fn assert_same_panel(name: &str, piece: &str, items: &[&str], change: impl Fn(&mut Value)) {
    // Both after the entrance, where what waits for its end has come.
    for after in [1.1, 2.1] {
        let [opening, late] = [false, true].map(|benched| {
            let (b, unit) = landed(&spec(piece, items, benched, &change), benched, after);
            panel(&b, unit)
        });
        assert_eq!(late, opening, "{name} on {piece}, {after} s after landing");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_wears_every_item_like_an_opening_piece() {
    for (id, item) in support::pack().effects()["equipment"].as_object().unwrap() {
        if item["active"] == true {
            assert_same_panel(id, PIECE, &[id], |_| {});
            assert_same_panel(id, PIECE, &[id, id], |_| {});
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_takes_every_strategy_like_an_opening_piece() {
    let bands = support::season().raw()["bands"].as_object().unwrap();
    for (id, band) in bands {
        let commands = band["skills"].as_array().into_iter().flatten();
        for command in std::iter::once("").chain(commands.map(|s| s["effectId"].as_str().unwrap())) {
            for piece in [PIECE, ELITE] {
                assert_same_panel(&format!("{id}/{command}"), piece, &[], |side| {
                    side["bandId"] = json!(id);
                    side["commandEffectId"] = json!(command);
                    side["bonds"] = five_bonds();
                });
            }
        }
    }
}

fn five_bonds() -> Value {
    // Active bonds that give 砾 nothing: the count is what 众志合一 reads.
    ["yanShip", "sargonShip", "siracusaShip", "ursusShip", "iberiaShip"]
        .into_iter()
        .map(|bond| (bond.to_owned(), json!({"active":true,"tier":1,"count":2,"layers":0})))
        .collect()
}

fn choice(id: &str) -> Value {
    json!([{"id":1,"key":format!("choice:{id}"),"data":{"effectId":id},"params":{"prepOk":true}}])
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_takes_every_choice_like_an_opening_piece() {
    let choices = support::pack().effects()["choices"].as_object().unwrap();
    for (id, _) in choices.iter().filter(|(_, plan)| !plan.is_null()) {
        assert_same_panel(id, PIECE, &[], |side| side["playerEffects"] = choice(id));
    }
}

/// HP and burn gauge a physical and an Arts hit from `unit` take off the enemy, with everything the unit's effects add to them.
fn hits(b: &mut Battle, unit: usize) -> [String; 2] {
    let enemy = super::bench_entry::foe(b).unwrap();
    [DamageType::Phys, DamageType::Arts].map(|kind| {
        let before = b.actors()[enemy].hp();
        b.deal_damage(enemy, crate::support::ordinary_damage(Some(unit), kind, 1000.));
        format!("{:.3} {}", before - b.actors()[enemy].hp(), b.dump()["actors"][enemy]["burn"])
    })
}

fn assert_same_hits(name: &str, items: &[&str], change: impl Fn(&mut Value)) -> [String; 2] {
    let [opening, late] = [false, true].map(|benched| {
        let (mut b, unit) = landed(&spec(PIECE, items, benched, &change), benched, 0.6);
        hits(&mut b, unit)
    });
    assert_eq!(late, opening, "{name}");
    late
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_deals_the_damage_its_items_strategy_and_choices_add() {
    let plain = assert_same_hits("nothing", &[], |_| {});
    for item in [
        "chess_item_3_02_e_a", // more damage to a distant enemy
        "chess_item_3_14_e_a", // extra Arts damage
        "chess_item_4_04_e_a", // more damage just after deployment
        "chess_item_4_05_e_a", // Arts damage burns
        "chess_item_5_01_e_a", // hits the lower of the two resistances
        "chess_item_6_12_e_a", // extra true damage
    ] {
        assert_ne!(assert_same_hits(item, &[item], |_| {}), plain, "{item} does nothing");
    }
    let weakness = assert_same_hits("以弱击伤", &[], |side| side["bandId"] = json!("band_weakness"));
    assert_ne!(weakness, plain);
    for id in ["allybuff_select_13", "allybuff_select_19"] {
        let with = assert_same_hits(id, &[], |side| side["playerEffects"] = choice(id));
        assert_ne!(with, plain, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_shows_the_boosts_on_its_panel() {
    let show = |items: &[&str], change: &dyn Fn(&mut Value)| {
        let (b, unit) = landed(&spec(PIECE, items, true, change), true, 0.6);
        let a = &b.actors()[unit];
        (a.attack(), a.max_hp(), a.defense())
    };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b;
    let content = |b: &Battle, unit: usize| b.actors()[unit].unit_content().unwrap().stats.clone();
    let (b, unit) = landed(&spec(PIECE, &[], true, |_| {}), true, 0.6);
    let base = content(&b, unit);
    let plain = show(&[], &|_| {});
    // 众志合一 with five active bonds: ATK and HP +40%.
    let united = show(&[], &|side| {
        side["bandId"] = json!("band_amiya");
        side["bonds"] = five_bonds();
    });
    assert!(near(united.0 - plain.0, 0.4 * base.atk) && near(united.1 - plain.1, 0.4 * base.max_hp));
    // DEF +20% on the item.
    let armored = show(&["chess_item_1_02_e_a"], &|_| {});
    assert!(near(armored.2 - plain.2, 0.2 * base.def));
    // 满血攻防 +30%.
    let flawless = show(&[], &|side| side["playerEffects"] = choice("allybuff_select_18"));
    assert!(near(flawless.0 - plain.0, 0.3 * base.atk) && near(flawless.2 - plain.2, 0.3 * base.def));
}

/// 以己之长 on a board with the elites 1 and 2 and the switcher, `after` the hand piece has taken the switcher's place.
fn elite_attack(switcher: &str, piece: &str) -> f64 {
    let spec = spec(piece, &[], true, |side| {
        side["bandId"] = json!("band_ioleta");
        let units = side["units"].as_array_mut().unwrap();
        units[0]["chessId"] = json!("chess_char_2_12_b");
        units[1]["chessId"] = json!("chess_char_1_08_b");
        units[2]["chessId"] = json!(switcher);
    });
    let (b, unit) = landed(&spec, true, 0.6);
    let buffs = b.actors()[unit].buffs();
    let band = buffs.iter().find(|buff| buff.key == "band:band_ioleta");
    band.map_or(0., |buff| buff.mods()["atkPct"].as_f64().unwrap())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_elite_from_the_hand_counts_the_elites_on_the_board_list_as_it_lands() {
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} vs {b}");
    near(elite_attack(ELITE_SWITCHER, ELITE), 0.3);
    near(elite_attack(SWITCHER, ELITE), 0.2);
    near(elite_attack(ELITE_SWITCHER, PIECE), 0.);
}

/// One seat whose field has the reserve medic (or Touch), and the battle after its first frames.
fn with_medic(key: &str, change: impl Fn(&mut Value)) -> (Battle, usize) {
    let mut side = medic_player(0, "band_equipment", "aceffect_band_78", 0);
    side["contentInfo"]["mapCommands"] = json!([{"seat":1,"bandId":"band_equipment","effectId":MEDICAL,
        "goldenChess":if key == TOUCH {2} else {0}}]);
    change(&mut side);
    let mut spec = field(vec![side]);
    spec["flags"]["layerGainsEnabled"] = json!(true);
    let mut b = built(support::pack(), spec).unwrap();
    for _ in 0..12 {
        support::step(&mut b).unwrap();
    }
    let medic = b.actors().iter().position(|a| a.key() == key && a.alive).unwrap();
    (b, medic)
}

fn bond(id: &str, tier: i64, layers: i64) -> Value {
    json!({(id):{"active":true,"tier":tier,"count":tier + 1,"layers":layers}})
}

fn mods(b: &Battle, unit: usize, key: &str) -> Value {
    let buffs = b.actors()[unit].buffs();
    buffs.iter().find(|buff| buff.key == key).map_or(Value::Null, |buff| buff.mods().clone())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn map_medics_take_the_effects_that_cover_every_character() {
    for key in [MEDIC, TOUCH] {
        let (b, i) = with_medic(key, |side| {
            side["commandEffectId"] = json!("");
            side["bandId"] = json!("band_amiya");
            side["bonds"] = five_bonds();
        });
        assert_eq!(mods(&b, i, "band:band_amiya"), json!({"atkPct":0.4,"hpPct":0.4}), "{key}");
        for (id, expected) in [
            ("allybuff_select_13", json!({"resIgnoreFlat":20})),
            ("allybuff_select_18", json!({"atkPct":0.3,"defPct":0.3})),
            ("allybuff_select_19", json!({"defIgnorePct":0.3})),
        ] {
            let (b, i) = with_medic(key, |side| side["playerEffects"] = choice(id));
            assert_eq!(mods(&b, i, &format!("choice:{id}#1")), expected, "{key} {id}");
        }
        // Ranged units, whoever they are, take 精准 at three members.
        let (b, i) = with_medic(key, |side| side["bonds"] = bond("preciShip", 2, 0));
        assert_eq!(mods(&b, i, "bond:preciShip")["defIgnorePct"], 0.3, "{key}");
        let (b, i) = with_medic(key, |side| side["bonds"] = bond("preciShip", 1, 0));
        assert_eq!(mods(&b, i, "bond:preciShip"), Value::Null, "{key}");
        let (b, i) = with_medic(key, |side| side["bonds"] = bond("emptyShip", 1, 0));
        assert_eq!(mods(&b, i, "bond:emptyShip")["physTakenMul"], 0.8, "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn map_medics_do_not_take_what_is_for_elite_pieces() {
    let (mut b, i) = with_medic(TOUCH, |side| {
        side["commandEffectId"] = json!("");
        side["bandId"] = json!("band_weakness");
        side["units"][0]["chessId"] = json!("chess_char_1_04_b");
    });
    assert_eq!(mods(&b, i, "band:band_weakness:attributes"), Value::Null);
    assert_ne!(mods(&b, 0, "band:band_weakness:attributes"), Value::Null);
    assert!(b.unit_hit_modifiers(i).weak_damage, "以弱击伤 covers every character");
    support::step(&mut b).unwrap();

    let (b, i) = with_medic(TOUCH, |side| {
        side["commandEffectId"] = json!("");
        side["bandId"] = json!("band_ioleta");
        side["units"][0]["chessId"] = json!("chess_char_1_04_b");
    });
    assert_eq!(mods(&b, i, "band:band_ioleta"), Value::Null);
    assert_eq!(mods(&b, 0, "band:band_ioleta")["atkPct"], 0.1);

    let (b, i) = with_medic(TOUCH, |side| side["bonds"] = bond("suntShip", 2, 0));
    assert_eq!(mods(&b, i, "bond:suntShip"), Value::Null);
    let (b, i) = with_medic(TOUCH, |side| side["bonds"] = bond("soloShip", 1, 0));
    assert_eq!(mods(&b, i, "bond:soloShip"), Value::Null);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn raid_at_fifty_layers_speeds_up_map_medics() {
    const KEY: &str = "bond:raidShip:aspd";
    for key in [MEDIC, TOUCH] {
        let (b, i) = with_medic(key, |side| side["bonds"] = bond("raidShip", 1, 50));
        assert_eq!(mods(&b, i, KEY)["aspd"], 50., "{key}");
        let (mut b, i) = with_medic(key, |side| side["bonds"] = bond("raidShip", 1, 49));
        assert_eq!(mods(&b, i, KEY), Value::Null, "{key}");
        b.gain_layers("raidShip", 1., true, Some(0), "garrison", None);
        for _ in 0..2 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(mods(&b, i, KEY)["aspd"], 50., "{key}");
        assert_eq!(mods(&b, 0, KEY)["aspd"], 50., "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swift_at_forty_layers_refunds_a_map_medics_skill() {
    // Three hundred layers make the refund certain; 39 are below the milestone.
    for (layers, expected) in [(300, 15.), (39, 0.)] {
        let (mut b, i) = with_medic(MEDIC, |side| side["bonds"] = bond("swiftShip", 1, layers));
        enter_fully(&mut b, i);
        b.gain_skill_points(i, 32., SpSource::Skill, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        let before = b.actors()[i].skill_point_ratio();
        b.end_skill(i);
        let gained = (b.actors()[i].skill_point_ratio() - before) * 32.;
        assert!((gained - expected).abs() < 1e-6, "{layers}: {gained}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn neighbour_and_range_bonds_reach_map_medics() {
    // The medic stands on (10, 2). 灵巧 covers the four sides of a member, 医道 the member's range.
    let beside = |id: &str, row: i32, col: i32, bonds: Value| {
        with_medic(MEDIC, |side| {
            side["bonds"] = bonds.clone();
            side["units"] = json!([{"kind":"chess","chessId":id,"uid":1,"row":row,"col":col,"dir":"LEFT",
                "items":[],"skillIndex":0,"potential":6}]);
        })
    };
    let skillful = bond("skillfulShip", 1, 0);
    let (b, i) = beside("chess_char_1_13_a", 9, 2, skillful.clone());
    assert_eq!(mods(&b, i, "bond:skillfulShip"), json!({"aspd":10.}));
    let (b, i) = beside("chess_char_1_13_a", 9, 3, skillful);
    assert_eq!(mods(&b, i, "bond:skillfulShip"), Value::Null);
    let (b, i) = beside("chess_char_4_26_a", 10, 3, bond("docShip", 2, 0));
    assert_ne!(mods(&b, i, "protect"), Value::Null);
    let (b, i) = beside("chess_char_4_26_a", 10, 3, bond("docShip", 1, 0));
    assert_eq!(mods(&b, i, "protect"), Value::Null);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn summons_take_only_the_choices_without_a_profession_mask() {
    let run = |change: &dyn Fn(&mut Value)| {
        let mut side = medic_player(0, "band_amiya", "", 0);
        side["bonds"] = five_bonds();
        side["units"] = json!([
            {"kind":"chess","chessId":"chess_char_4_05_a","uid":1,"row":9,"col":4,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6},
            {"kind":"token","tokenId":"token_10009_weedy_cannon","ownerUid":1,"row":9,"col":5,"dir":"RIGHT","items":[]}
        ]);
        change(&mut side);
        let mut b = built(support::pack(), field(vec![side])).unwrap();
        for _ in 0..12 {
            support::step(&mut b).unwrap();
        }
        let summon = b.actors().iter().position(|a| a.is_summon() && a.alive).unwrap();
        (b, summon)
    };
    let (b, i) = run(&|side| side["playerEffects"] = choice("allybuff_select_18"));
    assert_eq!(mods(&b, i, "choice:allybuff_select_18#1"), json!({"atkPct":0.3,"defPct":0.3}));
    assert_eq!(mods(&b, i, "band:band_amiya"), Value::Null);
    assert_ne!(mods(&b, 0, "band:band_amiya"), Value::Null);
    let (b, i) = run(&|side| side["playerEffects"] = choice("allybuff_select_19"));
    assert_eq!(mods(&b, i, "choice:allybuff_select_19#1"), Value::Null);
    assert_ne!(mods(&b, 0, "choice:allybuff_select_19#1"), Value::Null);
}

/// `board` stands on the field and `piece` joins them, or stands there from the start.
fn squad_talent(board: &[&str], piece: &str, benched: bool) -> (Battle, usize) {
    let mut spec = spec(piece, &[], benched, |_| {});
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let last = units.pop().unwrap();
    units.clear();
    for (i, id) in board.iter().enumerate() {
        units.push(json!({"uid":i + 1,"kind":"chess","chessId":id,"row":9,"col":3 + i,"dir":"LEFT","items":[]}));
    }
    units.push(last);
    let switcher = units.len() - 1;
    units[switcher]["col"] = json!(8);
    units[switcher]["uid"] = json!(if benched { 8 } else { 9 });
    let mut b = start(&spec);
    if benched {
        knock_out(&mut b, switcher);
    }
    let unit = joined(&b, 9).expect("the piece is on the field");
    for _ in 0..20 {
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.fault(), None);
    (b, unit)
}

/// The buff `key` holds on every unit of `covered`, whether the piece stood there from the start or joined, and not on
/// the plain operator beside them.
fn assert_squad_talent(key: &str, board: &[&str], piece: &str, covered: &[usize]) {
    for benched in [false, true] {
        let (b, unit) = squad_talent(board, piece, benched);
        for &uid in covered {
            let i = joined(&b, uid).unwrap();
            assert_ne!(mods(&b, i, key), Value::Null, "{key} on uid {uid}, {piece} joins late: {benched}");
        }
        let plain = joined(&b, 1).unwrap();
        assert_eq!(mods(&b, plain, key), Value::Null, "{key} on {} beside {unit}", board[0]);
    }
}

const PLAIN: &str = "chess_char_1_04_a"; // 野鬃

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn faction_talents_cover_pieces_that_join_and_come_with_them() {
    let (specter, skadi) = ("chess_char_4_10_a", "chess_char_3_11_a");
    assert_squad_talent("ghost2:abyss", &[PLAIN, specter], skadi, &[2, 9]);
    assert_squad_talent("ghost2:abyss", &[PLAIN, skadi], specter, &[2, 9]);
    let (closure, rhodes) = ("chess_char_5_21_a", "chess_char_3_18_a");
    assert_squad_talent("talent:closur:rhodes", &[PLAIN, closure], rhodes, &[2, 9]);
    assert_squad_talent("talent:closur:rhodes", &[PLAIN, rhodes], closure, &[2, 9]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn four_sui_with_the_last_one_from_the_hand_wake_shus_talent() {
    let shu = "chess_char_5_05_a";
    let sui = ["chess_char_4_07_a", "chess_char_6_17_a", "chess_char_4_07_a"]; // 余, 夕, 余
    for benched in [false, true] {
        for (board, piece) in [([shu, sui[0], sui[1]], sui[2]), ([sui[0], sui[1], sui[2]], shu)] {
            let (b, _) = squad_talent(&board, piece, benched);
            for uid in [1, 2, 3, 9] {
                let i = joined(&b, uid).unwrap();
                assert_eq!(mods(&b, i, "talent:shu:sui"), json!({"atkPct":0.12}), "uid {uid}, {piece} late: {benched}");
                assert!(b.actors()[i].buffs().iter().any(|f| f.key == "talent:shu:suiSp"), "uid {uid}");
            }
        }
        let (b, unit) = squad_talent(&[shu, sui[0], sui[1]], PLAIN, benched);
        assert_eq!(mods(&b, unit, "talent:shu:sui"), Value::Null, "three Sui are not enough");
    }
    let (b, unit) = squad_talent(&[shu, sui[0], sui[1], sui[2]], PLAIN, true);
    assert_eq!(mods(&b, unit, "talent:shu:sui"), json!({"atkPct":0.12}), "the talent covers any operator who joins");
}

/// The deck counts its Sui once, board and hand together: whoever waits in the hand, Shu included, counts at once.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sui_in_the_hand_count_for_shus_talent_from_the_opening() {
    let (shu, yu, dusk) = ("chess_char_5_05_a", "chess_char_4_07_a", "chess_char_6_17_a");
    let holds = |board: &[&str], hand: &[&str]| {
        let mut spec = spec(PLAIN, &[], false, |_| {});
        let side = &mut spec["players"][0];
        side["units"] = json!(
            board
                .iter()
                .enumerate()
                .map(|(i, id)| json!({"uid":i + 1,"kind":"chess","chessId":id,"row":9,"col":3 + i,"dir":"LEFT","items":[]}))
                .collect::<Vec<_>>()
        );
        side["bench"] = json!(
            hand.iter()
                .enumerate()
                .map(|(i, id)| json!({"uid":i + 20,"kind":"chess","chessId":id,"items":[],"idx":i,"bonds":["yanShip"]}))
                .collect::<Vec<_>>()
        );
        let b = start(&spec);
        let units: Vec<_> = (1..=board.len()).map(|uid| joined(&b, uid).unwrap()).collect();
        let atk = units.iter().all(|&i| mods(&b, i, "talent:shu:sui") == json!({"atkPct":0.12}));
        let sp = units.iter().all(|&i| b.actors()[i].buffs().iter().any(|f| f.key == "talent:shu:suiSp"));
        assert_eq!(atk, sp);
        atk
    };
    assert!(holds(&[PLAIN, shu, yu], &[dusk, yu]));
    assert!(holds(&[PLAIN, yu], &[shu, dusk, yu]));
    assert!(!holds(&[PLAIN, shu, yu], &[dusk]));
    assert!(!holds(&[PLAIN, yu, dusk], &[yu, dusk]), "no Shu in the deck");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deployment_cuts_and_opening_skill_points_reach_pieces_that_join() {
    let cost = |board: &[&str], piece: &str, uid: usize, benched: bool| {
        let (b, _) = squad_talent(board, piece, benched);
        b.actors()[joined(&b, uid).unwrap()].base_deployment_cost()
    };
    let (mlyss, halo) = ("chess_char_6_19_a", "chess_char_2_22_a");
    let base = cost(&[PLAIN], halo, 9, true);
    assert_eq!(cost(&[PLAIN, mlyss], halo, 9, true), base - 2.);
    assert_eq!(cost(&[PLAIN, mlyss], halo, 9, false), base - 2.);
    assert_eq!(cost(&[PLAIN, halo], mlyss, 2, true), base - 2.);
    let plain = cost(&[PLAIN], PIECE, 9, true);
    assert_eq!(cost(&[PLAIN, mlyss], PIECE, 9, true), plain);

    // 荒芜拉普兰德 joins first, then a Siracusan who lands after her has the points.
    let points = |first: &str| {
        let mut spec = spec(first, &[], true, |_| {});
        let side = &mut spec["players"][0];
        side["units"][1]["chessId"] = json!(SWITCHER);
        let mut second = side["bench"][0].clone();
        second["uid"] = json!(10);
        side["bench"][0]["idx"] = json!(1); // the rightmost piece joins first
        second["bonds"] = json!(["kazimierzShip"]);
        second["chessId"] = json!("chess_char_3_13_a");
        side["bench"].as_array_mut().unwrap().push(second);
        let mut b = start(&spec);
        knock_out(&mut b, 2);
        assert!(joined(&b, 9).is_some() && joined(&b, 10).is_none(), "{first} joins first");
        knock_out(&mut b, 1);
        let unit = joined(&b, 10).unwrap();
        b.actors()[unit].skill_points()
    };
    assert_eq!(points("chess_char_6_06_a"), points(PIECE) + 6.);
}

/// Six 卡西米尔 with `items` on 野鬃 (uid 1), who falls, goes to the hand and comes back in 砾's place: her panel and the
/// HP she loses over three seconds, both times. None when an item revives her instead.
fn returned(items: &[&str], change: impl Fn(&mut Value)) -> Option<[(BTreeMap<String, String>, f64); 2]> {
    let mut spec = kazimierz_spec(json!([{"uid":9,"kind":"chess","chessId":"chess_char_1_12_a","items":[],"idx":0,
        "bonds":["kazimierzShip"]}]));
    let side = &mut spec["players"][0];
    side["units"][0]["items"] = json!(items);
    change(side);
    let mut b = start(&spec);
    let show = |b: &mut Battle| {
        let landed = b.actors()[0].deployed_at();
        let [before, after] = [0.6, 3.6].map(|after| {
            while b.time() < landed + after - 1e-6 {
                support::step(b).unwrap();
            }
            b.actors()[0].hp()
        });
        (panel(b, 0), before - after)
    };
    let first = show(&mut b);
    knock_out(&mut b, 0);
    if joined(&b, 9).is_none() {
        assert!(b.actors()[0].alive || b.actors()[0].has_reborn_card(), "{items:?}");
        return None;
    }
    wait(&mut b, REDEPLOYED);
    knock_out(&mut b, 1);
    assert!(b.actors()[0].alive, "she comes back");
    let again = show(&mut b);
    assert_eq!(b.fault(), None);
    Some([first, again])
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_that_returns_from_the_hand_has_every_effect_once() {
    let (mut wrong, mut compared) = (Vec::new(), 0);
    for (id, item) in support::pack().effects()["equipment"].as_object().unwrap() {
        if item["active"] == true {
            let shown = returned(&[id], |side| {
                side["bandId"] = json!("band_ioleta");
                side["units"][0]["chessId"] = json!("chess_char_1_04_b");
                side["units"][1]["chessId"] = json!("chess_char_2_06_b");
                side["bench"][0]["chessId"] = json!("chess_char_1_12_b");
                side["playerEffects"] = choice("allybuff_select_18");
            });
            let Some([mut first, mut again]) = shown else { continue };
            compared += 1;
            // Their size follows the battle's clock (gloves), the tile (front guard) or the number of deployments (respirator): the
            // second one has exactly one layer more.
            let varying: &[&str] = match &id[..15] {
                "chess_item_2_10" => &["aspd", ":glove"],
                "chess_item_3_05" => &["maxHp", ":front"],
                "chess_item_3_12" => {
                    let blocks = |shown: &(BTreeMap<String, String>, f64)| shown.0["blockCnt"].parse::<f64>().unwrap();
                    assert_eq!((blocks(&first), blocks(&again)), (2., 3.), "{id}");
                    &["atk", "blockCnt", ":breath"]
                }
                _ => &[],
            };
            for shown in [&mut first, &mut again] {
                shown.0.retain(|key, _| !varying.iter().any(|end| key.ends_with(end)));
            }
            if again != first {
                wrong.push((id, first, again));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(compared > 50, "{compared}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_elite_that_returns_from_the_hand_counts_the_board_list_again() {
    let mut spec = kazimierz_spec(json!([{"uid":9,"kind":"chess","chessId":"chess_char_1_12_a","items":[],"idx":0,
        "bonds":["kazimierzShip"]}]));
    let side = &mut spec["players"][0];
    side["bandId"] = json!("band_ioleta");
    side["units"][0]["chessId"] = json!("chess_char_1_04_b");
    side["units"][1]["chessId"] = json!("chess_char_2_06_b");
    let mut b = start(&spec);
    let attack = |b: &Battle, unit| mods(b, unit, "band:band_ioleta")["atkPct"].as_f64().unwrap();
    assert_eq!([attack(&b, 0), attack(&b, 1)], [0.2, 0.2]);
    // The plain piece takes the first elite's place: one elite is left on the list.
    knock_out(&mut b, 0);
    for (out, into) in [(1, 0), (0, 1), (1, 0)] {
        wait(&mut b, REDEPLOYED);
        knock_out(&mut b, out);
        let back = &b.actors()[into];
        assert!(back.alive);
        assert_eq!(attack(&b, into), 0.1);
        assert_eq!(back.hp(), back.max_hp());
    }
}

/// `piece` beside `neighbour` and a plain operator, there from the start or in the switcher's place.
fn beside(neighbour: &str, piece: &str, late: bool) -> (Battle, usize) {
    let place = |uid: usize, id: &str, row: usize, col: usize| {
        json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"LEFT","items":[]})
    };
    let mut spec = kazimierz_spec(json!([]));
    let side = &mut spec["players"][0];
    side["bonds"] = json!({});
    let mut units = vec![place(1, neighbour, 9, 5), place(2, PLAIN, 10, 6)];
    if late {
        units.push(place(3, SWITCHER, 9, 6));
        side["bench"] = json!([{"uid":9,"kind":"chess","chessId":piece,"items":[],"idx":0,"bonds":["kazimierzShip"]}]);
    } else {
        units.push(place(9, piece, 9, 6));
    }
    side["units"] = json!(units);
    let mut b = start(&spec);
    if late {
        knock_out(&mut b, 2);
    }
    let unit = joined(&b, 9).unwrap_or_else(|| panic!("{piece} is on the field"));
    (b, unit)
}

/// The buffs each of the three holds from another one, `frames` after the piece's landing, as (holder and source uid,
/// key without the source's actor number) and mods.
fn given(neighbour: &str, piece: &str, late: bool, frames: usize) -> BTreeMap<(String, String), String> {
    let (mut b, _) = beside(neighbour, piece, late);
    for _ in 0..frames {
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.fault(), None, "{piece}");
    let mut out = BTreeMap::new();
    for uid in [1, 2, 9] {
        let Some(i) = joined(&b, uid) else { continue };
        for buff in b.dump()["actors"][i]["buffs"].as_array().unwrap() {
            // The dump counts sources from 1.
            let Some(source) = buff["source"].as_u64().map(|s| b.actors()[s as usize - 1].uid().clone()) else {
                continue;
            };
            if source != json!(uid) {
                let key = buff["key"].as_str().unwrap().trim_end_matches(|c: char| c.is_ascii_digit());
                out.insert((format!("{uid} from {source}"), key.to_owned()), buff["mods"].to_string());
            }
        }
    }
    out
}

/// Every operator's auras and other gifts, both ways: to the piece that lands from the hand and from it, on the frame it
/// lands and once they have settled after its entrance.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_gives_and_takes_every_aura_as_it_lands() {
    let pack = support::pack();
    let mut auras = 0;
    for id in pack.effects()["units"].as_object().unwrap().keys() {
        if !id.starts_with("chess_char") || id.contains("diy") {
            continue;
        }
        for (neighbour, piece) in [(PLAIN, id.as_str()), (id.as_str(), PLAIN)] {
            for frames in [1, 50] {
                let mut open = given(neighbour, piece, false, frames);
                let mut late = given(neighbour, piece, true, frames);
                for side in [&mut open, &mut late] {
                    side.retain(|(_, key), mods| {
                        if key == "trait:bard:" {
                            // A bard's regen takes her ATK at each trigger, and 浊心斯卡蒂's ATK is up after the
                            // switcher's fall: only who has it is compared.
                            mods.clear();
                        }
                        // 凛御银灰's opening gift is for those who deploy after her.
                        // 魔王's motes travel to their targets, so a single frame shifts first contact.
                        key != "cetsyr:mote:" && key != "svash2:open"
                    });
                }
                assert_eq!(open, late, "{neighbour} beside {piece}, frame {frames}");
                auras += open.len();
            }
        }
    }
    assert!(auras > 100, "only {auras} gifts compared");
}

/// What a kit does when something happens to others looks for its holders among the pieces from the hand too.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_piece_from_the_hand_answers_what_happens_to_others() {
    // 淬羽赫默's third skill: once, a lethal hit on an operator in her range leaves it at 1 HP.
    let saved = |late| {
        let (mut b, unit) = beside(PLAIN, "chess_char_4_20_b", late);
        enter_fully(&mut b, unit);
        b.gain_skill_points(unit, 99., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        b.activate_ready_skill(unit, SkillActivation::Remote);
        for _ in 0..90 {
            if !b.actors()[unit].active {
                support::step(&mut b).unwrap();
            }
        }
        assert!(b.actors()[unit].active, "her skill is on");
        support::step(&mut b).unwrap();
        let ally = joined(&b, 1).unwrap();
        knock_out(&mut b, ally);
        b.actors()[ally].is_alive()
    };
    assert!(saved(false));
    assert!(saved(true));
}
