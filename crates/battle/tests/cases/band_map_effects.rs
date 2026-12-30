use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::effect_content::{map_grant, preset_rows};

pub(crate) const MEDIC: &str = "char_605_cmedic";
pub(crate) const TOUCH: &str = "char_613_acmedc";
pub(crate) const MEDICAL: &str = "aceffect_band_61";
const EQUIPMENT: &str = "aceffect_band_78";

pub(crate) fn player(seat: usize, band: &str, command: &str, golden: usize) -> Value {
    let units: Vec<_> = (0..golden.max(1)).map(|i| json!({
        "kind":"chess", "chessId":if golden > 0 {"chess_char_1_04_b"} else {"chess_char_1_04_a"},
        "uid":1+seat*10+i,"row":9,"col":4+i,"dir":"RIGHT","items":[],"skillIndex":1,"potential":6
    })).collect();
    json!({"playerId":format!("p{seat}"),"seat":seat,"side":"L","colOffset":seat*8,
           "bandId":band,"commandEffectId":command,"units":units})
}

pub(crate) fn field(players: Vec<Value>) -> Value {
    let mut spec = crate::base_spec();
    spec["stageId"] = json!("act3autochess_m01");
    spec["modeId"] = json!("mode_multi_normal");
    spec["kind"] = json!(if players.len() == 1 {
        "normal"
    } else {
        "unite"
    });
    spec["rect"] = json!({"r0":9,"r1":12,"c0":0,"c1":if players.len() == 1 {10} else {20}});
    spec["flags"]["layerGainsEnabled"] = false.into();
    spec["flags"]["leadIn"] = 0.into();
    spec["players"] = json!(players);
    spec
}

pub(crate) fn built(pack: &Pack, spec: Value) -> Result<Battle, String> {
    let mut data = pack.resolve(&spec)?;
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data)
}

fn medics(b: &Battle) -> Vec<(String, (i32, i32), String)> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.alive && matches!(a.key(), MEDIC | TOUCH))
        .map(|(i, a)| {
            (
                a.key().into(),
                a.tile(),
                b.actor_player_id(i).unwrap().into(),
            )
        })
        .collect()
}

fn assert_medics(mut b: Battle, expected: &[(&str, (i32, i32), &str)]) {
    assert!(medics(&b).is_empty());
    support::step(&mut b).unwrap();
    let expected: Vec<_> = expected
        .iter()
        .map(|&(unit, tile, player)| (unit.into(), tile, player.into()))
        .collect();
    assert_eq!(medics(&b), expected);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn steadfast_reaches_map_medics_on_their_own_field() {
    let pack = support::pack();
    for (golden, key, base) in [(0, MEDIC, 1202.), (2, TOUCH, 1314.)] {
        for gains in [false, true] {
            let mut left = player(0, "band_equipment", MEDICAL, golden);
            left["bonds"] = json!({"steadShip":{"count":2,"active":true,"tier":1,"layers":9}});
            let right = player(1, "band_equipment", EQUIPMENT, 0);
            let mut spec = field(if gains { vec![left] } else { vec![left, right] });
            spec["flags"]["layerGainsEnabled"] = gains.into();
            let mut b = built(pack, spec).unwrap();
            support::step(&mut b).unwrap();
            let mut seen = [false; 2];
            for (i, a) in b
                .actors()
                .iter()
                .enumerate()
                .filter(|(_, a)| a.key() == key)
            {
                let seat = b.field_slot(i);
                seen[seat] = true;
                // Nine Steadfast layers give the seat's own medic 35.8% more HP.
                let expected = if seat == 0 { base * 1.358 } else { base };
                assert!(
                    (a.max_hp() - expected).abs() < 0.01,
                    "{key} seat {seat} hp {}",
                    a.max_hp()
                );
                assert_eq!(a.current_hp(), a.max_hp());
            }
            assert_eq!(seen, [true, !gains]);
            if gains {
                assert_eq!(
                    b.gain_layers("steadShip", 1., true, Some(0), "garrison", None),
                    1.
                );
                support::step(&mut b).unwrap();
                let medic = b.actors().iter().find(|a| a.key() == key).unwrap();
                assert!(
                    (medic.max_hp() - base * 1.37).abs() < 0.01,
                    "{}",
                    medic.max_hp()
                );
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn current_command_selects_real_map_aliases_by_condition_seat_and_side() {
    let pack = support::pack();
    let run = |players: Vec<Value>, expected: &[(&str, (i32, i32), &str)]| {
        assert_medics(built(pack, field(players)).unwrap(), expected);
    };
    run(vec![player(0, "band_equipment", EQUIPMENT, 0)], &[]);
    run(vec![player(0, "band_amedic", EQUIPMENT, 0)], &[]);
    for (golden, unit) in [(0, MEDIC), (1, MEDIC), (2, TOUCH)] {
        let lead = player(0, "band_equipment", MEDICAL, golden);
        run(vec![lead.clone()], &[(unit, (10, 2), "p0")]);
        run(
            vec![lead, player(1, "band_equipment", EQUIPMENT, 2)],
            &[(unit, (10, 2), "p0"), (unit, (10, 10), "p1")],
        );
    }

    let mut single = player(0, "band_equipment", EQUIPMENT, 0);
    single["contentInfo"]["mapCommands"] = json!([
        {"seat":1,"bandId":"band_equipment","effectId":MEDICAL,"goldenChess":2}
    ]);
    // The ordinary field has four scene seats but one participant.
    run(vec![single.clone()], &[(TOUCH, (10, 2), "p0")]);
    single["contentInfo"]["mapCommands"][0]["goldenChess"] = 1.into();
    run(vec![single.clone()], &[(MEDIC, (10, 2), "p0")]);
    single["contentInfo"]["globalMapEffects"] = json!([
        {"seat":2,"effectId":MEDICAL,"goldenChess":2}
    ]);
    single["contentInfo"]["mapCommands"] = json!([]);
    run(vec![single.clone()], &[(TOUCH, (10, 2), "p0")]);
    single["contentInfo"]["globalMapEffects"] = json!([]);
    run(vec![single], &[]);

    let mut a = player(0, "band_equipment", MEDICAL, 2);
    let mut b = player(1, "band_equipment", MEDICAL, 0);
    run(
        vec![a.clone(), b.clone()],
        &[(MEDIC, (10, 2), "p0"), (MEDIC, (10, 10), "p1")],
    );
    b["commandEffectId"] = EQUIPMENT.into();
    run(
        vec![a.clone(), b.clone()],
        &[(TOUCH, (10, 2), "p0"), (TOUCH, (10, 10), "p1")],
    );
    a["units"][0]["row"] = 10.into();
    a["units"][0]["col"] = 2.into();
    run(vec![a, b], &[(TOUCH, (10, 10), "p1")]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn boss_uses_the_other_alias_pair_and_field_sides() {
    let pack = support::pack();
    let mut spec = field(vec![
        player(0, "band_equipment", MEDICAL, 2),
        player(1, "band_equipment", EQUIPMENT, 0),
    ]);
    spec["kind"] = json!("boss");
    spec["boss"] = json!({"poolHp":1000,"poolMax":1000});
    spec["players"][1]["side"] = json!("R");
    spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
    spec["spawns"] = json!([]);
    spec["routes"] = json!([]);
    assert_medics(
        built(pack, spec).unwrap(),
        &[(TOUCH, (3, 2), "p0"), (TOUCH, (3, 18), "p1")],
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_or_absent_predefine_is_never_replaced_at_another_alias() {
    let pack = support::pack();
    let spec = field(vec![player(0, "band_equipment", MEDICAL, 0)]);
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["mapChars"]
        .as_array_mut()
        .unwrap()
        .retain(|slot| slot["alias"] != "char_605_cmedic#1");
    assert_medics(support::build(&spec, &data).unwrap(), &[]);
    let mut spec = spec;
    spec["rect"]["c0"] = 3.into();
    assert_medics(built(pack, spec).unwrap(), &[]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn all_61_openings_and_73_current_commands_resolve_real_battle_rows() {
    let pack = support::pack();
    let bands = &support::season().raw()["bands"];
    let bands = bands.as_object().unwrap();
    let effects = pack.effects();
    let skills: std::collections::BTreeSet<_> = bands
        .values()
        .flat_map(|band| {
            band["skills"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|skill| skill["effectId"].as_str().unwrap())
        })
        .collect();
    assert_eq!((bands.len(), skills.len()), (61, 73));
    let spec = field(vec![player(0, "band_equipment", EQUIPMENT, 0)]);
    let resolved = pack.resolve(&spec).unwrap();
    let rows = resolved["unit"]["units"][0].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    for band in bands.keys() {
        for command in std::iter::once("").chain(skills.iter().copied()) {
            let p = player(0, band, command, 0);
            simcore_effects::prepare_player(&p, effects, rows, true)
                .unwrap_or_else(|error| panic!("{band}/{command}: {error}"));
            let rows = preset_rows(&p, effects).unwrap();
            assert_eq!(
                rows.iter()
                    .filter(|r| map_grant(r, effects).unwrap().is_some())
                    .count(),
                if command == MEDICAL || command.is_empty() && band == "band_amedic" {
                    2
                } else {
                    0
                },
                "{band}/{command}"
            );
        }
    }
    let mut modified = effects.clone();
    let p = player(0, "band_equipment", EQUIPMENT, 0);
    modified["effects"][EQUIPMENT][0]["bbKey"] = "unknown_battle_key".into();
    let error = simcore_effects::prepare_player(&p, &modified, rows, true).unwrap_err();
    assert!(
        error.contains("unknown_battle_key") && error.contains(EQUIPMENT),
        "{error}"
    );
    let p = player(0, "band_equipment", "missing_command", 0);
    let error = simcore_effects::prepare_player(&p, effects, rows, true).unwrap_err();
    assert!(
        error.contains("unsupported preset record") && error.contains("missing_command"),
        "{error}"
    );
    let p = player(0, "band_equipment", MEDICAL, 0);
    let mut modified = effects.clone();
    modified["effects"][MEDICAL][0]["p"]["common_condition"] = "missing_condition".into();
    let error = simcore_effects::prepare_player(&p, &modified, rows, true).unwrap_err();
    assert!(
        error.contains("missing_condition") && error.contains(MEDICAL),
        "{error}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deputy_reaches_map_medics_on_their_own_field() {
    let pack = support::pack();
    for (golden, key, base) in [(0, MEDIC, 102.), (2, TOUCH, 135.)] {
        for gains in [false, true] {
            let mut left = player(0, "band_equipment", MEDICAL, golden);
            left["bonds"] = json!({"deputShip":{"count":2,"active":true,"tier":1,"layers":9}});
            let right = player(1, "band_equipment", EQUIPMENT, 0);
            let mut spec = field(if gains { vec![left] } else { vec![left, right] });
            spec["flags"]["layerGainsEnabled"] = gains.into();
            let mut b = built(pack, spec).unwrap();
            support::step(&mut b).unwrap();
            let mut seen = [false; 2];
            for (i, a) in b
                .actors()
                .iter()
                .enumerate()
                .filter(|(_, a)| a.key() == key)
            {
                let seat = b.field_slot(i);
                seen[seat] = true;
                let expected = if seat == 0 { base * 1.258 } else { base };
                assert!(
                    (a.defense() - expected).abs() < 0.01,
                    "{key} seat {seat} defense {}",
                    a.defense()
                );
            }
            assert_eq!(seen, [true, !gains]);
            if gains {
                assert_eq!(
                    b.gain_layers("deputShip", 1., true, Some(0), "garrison", None),
                    1.
                );
                support::step(&mut b).unwrap();
                let medic = b.actors().iter().find(|a| a.key() == key).unwrap();
                assert!(
                    (medic.defense() - base * 1.27).abs() < 0.01,
                    "{}",
                    medic.defense()
                );
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn map_medics_intrinsic_attack() {
    for (golden, key, expected) in [(0, MEDIC, 332. * 1.04), (2, TOUCH, 490.)] {
        let side = player(0, "band_equipment", MEDICAL, golden);
        let mut b = built(support::pack(), field(vec![side])).unwrap();
        support::step(&mut b).unwrap();
        let medic = b.actors().iter().find(|a| a.key() == key).unwrap();
        assert!(
            (medic.attack() - expected).abs() < 0.01,
            "{key} {}",
            medic.attack()
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shu_seasons_reaches_map_medics() {
    for (golden, key, base) in [(0, MEDIC, 1202.), (2, TOUCH, 1314.)] {
        for professions in [2, 3, 4] {
            let mut side = player(0, "band_equipment", MEDICAL, golden);
            // With only defenders, a medic supplies the second profession.
            // Beside a vanguard and Shu it supplies the third.
            if professions == 2 {
                for u in side["units"].as_array_mut().unwrap() {
                    u["chessId"] = json!(if golden == 0 {
                        "chess_char_1_14_a"
                    } else {
                        "chess_char_1_14_b"
                    });
                }
            }
            for (uid, id) in [
                (5, "chess_char_5_05_a"),
                (
                    6,
                    if professions == 4 {
                        "chess_char_4_01_a"
                    } else {
                        "chess_char_1_14_a"
                    },
                ),
            ] {
                side["units"].as_array_mut().unwrap().push(json!({
                    "kind":"chess","chessId":id,"uid":uid,"row":11,"col":uid-2,
                    "dir":"RIGHT","items":[],"skillIndex":1,"potential":1
                }));
            }
            let mut spec = field(vec![side]);
            spec["stageId"] = json!("act3autochess_m02");
            spec["flags"]["leadIn"] = json!(3.8);
            spec["flags"]["dpInit"] = json!(99);
            let mut b = built(support::pack(), spec).unwrap();
            for _ in 0..100 {
                support::step(&mut b).unwrap();
            }
            let medic = b.actors().iter().find(|a| a.key() == key).unwrap();
            assert!(
                b.actors()
                    .iter()
                    .filter(|a| a.is_operator())
                    .all(|a| a.alive)
            );
            let expected = base * if professions >= 3 { 1.12 } else { 1. };
            assert!(
                (medic.max_hp() - expected).abs() < 0.01,
                "{key} {professions} {}",
                medic.max_hp()
            );
        }
    }
}

#[derive(Debug, Default)]
struct Warfarin(Vec<usize>);

const WARFARIN: &str = "chess_char_4_26_a";
const FERRYMAN: &str = "chess_char_1_10_a";

/// 华法琳 (heals one target, lowest HP ratio first) facing left with a 摆渡人 in front of her, on m01 in a
/// single-seat battle that places the reserve medic just left of her. Until her first heal the 摆渡人 and
/// the reserve medic are held at the given HP ratios; returns whether that heal went to the medic.
fn warfarin_heals_the_reserve_medic(ferryman: f64, medic: f64) -> bool {
    let pack = support::pack();
    let mut p = player(0, "band_equipment", MEDICAL, 0);
    p["units"] = json!([
        {"kind":"chess","chessId":WARFARIN,"uid":1,"row":10,"col":3,"dir":"LEFT","items":[],"skillIndex":0,"potential":6},
        {"kind":"chess","chessId":FERRYMAN,"uid":2,"row":11,"col":2,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}
    ]);
    let mut b = built(pack, field(vec![p])).unwrap();
    support::step(&mut b).unwrap();
    let find = |b: &Battle, key: &str| b.actors().iter().position(|a| a.key() == key).unwrap();
    let (healer, ally, reserve) = (find(&b, WARFARIN), find(&b, FERRYMAN), find(&b, MEDIC));
    for j in [ally, reserve] {
        assert!(b.in_current_range(healer, j), "{j} out of range");
    }
    b.hooks_mut()
        .on_attack_heal
        .on(1000, false, |b, i, j, _, _, _| {
            if b.actors()[i].key() == WARFARIN {
                b.content_mut().get_or_default::<Warfarin>().0.push(j);
            }
        });
    for _ in 0..600 {
        if let Some(&j) = b.content().get::<Warfarin>().and_then(|h| h.0.first()) {
            return j == reserve;
        }
        for (j, ratio) in [(ally, ferryman), (reserve, medic)] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        support::step(&mut b).unwrap();
    }
    panic!("no heal");
}

// A tie in healing priority goes to the unit created first. The map's own units, such as the reserve
// medic, are created before the player's pieces, so at equal HP ratios the medic is healed first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heal_ties_go_to_the_map_reserve_medic_before_the_pieces() {
    assert!(warfarin_heals_the_reserve_medic(0.5, 0.5));
}

// Control: a lower HP ratio still comes first, whoever was created first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_lower_hp_ratio_beats_the_reserve_medic() {
    assert!(!warfarin_heals_the_reserve_medic(0.4, 0.5));
    assert!(warfarin_heals_the_reserve_medic(0.5, 0.4));
}

// HP ratios are compared in buckets of 0.001. 0.5002 and 0.5008 share bucket 500, so the tie goes to
// the reserve medic, created first, though the 摆渡人 is a little lower.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heal_hp_ratios_within_a_thousandth_bucket_tie() {
    assert!(warfarin_heals_the_reserve_medic(0.5002, 0.5008));
}

// Control: 0.4999 and 0.5001 are closer but fall in buckets 499 and 500, so the lower one is healed first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heal_hp_ratios_across_a_bucket_boundary_keep_their_order() {
    assert!(!warfarin_heals_the_reserve_medic(0.4999, 0.5001));
}

#[derive(Debug, Default)]
struct TouchHeals(Vec<(f64, usize)>);

// 触痕 S3's extra heal looks for the lowest ally around the patient, the patient included, and never comes back to
// herself, however low she is.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn touch_never_gives_herself_the_extra_heal() {
    let mut side = player(0, "band_equipment", MEDICAL, 2);
    side["units"][0]["row"] = json!(10);
    side["units"][0]["col"] = json!(3);
    let mut b = built(support::pack(), field(vec![side])).unwrap();
    support::step(&mut b).unwrap();
    let touch = b.actors().iter().position(|a| a.key() == TOUCH).unwrap();
    assert_eq!((b.actors()[0].tile(), b.actors()[touch].tile()), ((10, 3), (10, 2)));
    b.hooks_mut()
        .on_heal
        .observe_all(-1000, false, |b, source, target, _, _| {
            if source.is_some_and(|i| b.actors()[i].key() == TOUCH) {
                let t = b.time();
                b.content_mut().get_or_default::<TouchHeals>().0.push((t, target));
                // The patient is above her when the extra heal looks for the lowest.
                let max = b.actors()[0].max_hp();
                b.actor_mut(0).set_current_hp(max * 0.9);
            }
        });
    for _ in 0..40 * 30 {
        for (j, ratio) in [(0, 0.5), (touch, 0.6)] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
        b.gain_skill_points(touch, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        if !b.actors()[touch].active {
            b.activate_ready_skill(touch, SkillActivation::Explicit);
        }
        support::step(&mut b).unwrap();
        let heals = b.content().get::<TouchHeals>().map_or(&[][..], |h| &h.0);
        // The heal and its extra one share a frame; one of the two shots may be for herself.
        if let Some(pair) = heals.windows(2).find(|w| w[0].0 == w[1].0) {
            assert_eq!(pair[1].1, 0);
            return;
        }
    }
    panic!("no extra heal");
}
