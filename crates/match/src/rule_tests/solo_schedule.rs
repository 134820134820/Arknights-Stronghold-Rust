// The enemy effect schedule of solo regulation level 20. The rows carry each effect through
// hpMul / atkMul / supplyHpMul; these checks hold the battle to the effects themselves: every enemy
// multiplies exactly the buffs whose `enemy_exclude` does not name it.
use super::*;
use crate::{flow::phases::Flow, match_state::Phase, waves::round_mods};
use simcore::{field::FieldInput, pack::Pack};
use simcore_season::gamedata::Modes;
use std::collections::BTreeSet;

const SCHEDULE: [&[&str]; 15] = [
    &["7"],
    &["7"],
    &[],
    &["7"],
    &["2_3"],
    &["7"],
    &["11"],
    &[],
    &["16"],
    &["38"],
    &["7"],
    &["2_3"],
    &["27"],
    &["27"],
    &["2"],
];

/// The independent raw wave definitions serve as a baseline for checking battle scaling.
fn season_data() -> (Arc<Value>, Arc<Pack>, &'static Value) {
    static DEFS: OnceLock<Value> = OnceLock::new();
    let defs = DEFS.get_or_init(|| {
        let path = release_dir().join("battle.json");
        let bytes = std::fs::read(path).unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["wave"].take()
    });
    (release().raw().clone(), release().pack.clone(), defs)
}

fn excludes(buff: &Value) -> BTreeSet<&str> {
    buff["bbStr"]["enemy_exclude"]
        .as_str()
        .unwrap()
        .split('|')
        .collect()
}

/// (max_hp, atk) factors the effects active at `round` give `key`, each buff under its own list.
fn effect_factors(raw: &Value, key: &str, round: usize) -> (f64, f64) {
    let (mut hp, mut atk) = (1., 1.);
    for id in SCHEDULE[..round].iter().flat_map(|r| r.iter()) {
        for buff in raw["effects"][format!("aceffect_enemy_{id}")]["buffs"]
            .as_array()
            .unwrap()
        {
            if excludes(buff).contains(key) {
                continue;
            }
            hp *= buff["bb"]["max_hp"].as_f64().unwrap_or(1.);
            atk *= buff["bb"]["atk"].as_f64().unwrap_or(1.);
        }
    }
    (hp, atk)
}

/// Equal within a relative 1e-6.
fn close(got: f64, want: f64) -> bool {
    (got - want).abs() <= 1e-6 * want.abs().max(f64::MIN_POSITIVE)
}

const DEVICE: &str = "enemy_9016_acstmr";
const HIT_COUNT_DEVICE: &str = "enemy_1196_msfyin";
const ECHO_DEVICE: &str = "enemy_9023_acdums";
const EVENT: &str = "enemy_9012_acloon";
const NORMAL: &str = "enemy_1000_gopro_2";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn supply_exempt_enemies_are_the_supply_lines_devices() {
    let (raw, _, defs) = season_data();
    let round: BTreeSet<&str> = simcore_model::wave_content::ROUND_EFFECT_EXCLUDED
        .into_iter()
        .collect();
    let mut lists = BTreeSet::new();
    for id in SCHEDULE.iter().flat_map(|r| r.iter()) {
        for buff in raw["effects"][format!("aceffect_enemy_{id}")]["buffs"]
            .as_array()
            .unwrap()
        {
            lists.insert(excludes(buff));
        }
    }
    // Two lists in the schedule: the five event enemies, and those plus the sixteen devices.
    assert_eq!(lists.len(), 2);
    assert!(lists.contains(&round));
    let supply = lists.iter().find(|l| **l != round).unwrap();
    let devices: BTreeSet<&str> = supply.difference(&round).copied().collect();
    assert_eq!(devices.len(), 16);
    // The enemies whose kits divide their health by supplyHpMul (hitCount; helm_shell and echo with
    // supplyExempt) are exactly those devices.
    let mut dividing = BTreeSet::new();
    for def in defs.as_object().unwrap().values() {
        let ability = &def["ability"];
        if ability["kind"] == "hitCount"
            || (matches!(ability["kind"].as_str(), Some("helm_shell" | "echo"))
                && ability["supplyExempt"] == true)
        {
            dividing.insert(def["key"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(
        dividing,
        devices
            .iter()
            .map(|k| (*k).to_owned())
            .collect::<BTreeSet<_>>()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn solo_20_enemies_take_each_effect_under_its_own_exclusion_list() {
    let (raw, pack, defs) = season_data();
    let modes = Modes::new(raw.clone());
    let gd = modes.get("mode_single_20").unwrap();
    let seat: Seat = serde_json::from_value(json!({"playerId": "p", "seat": 0})).unwrap();
    let mut game = Match::new(gd.clone(), MatchOptions { seed: 1016 }, vec![seat]).unwrap();
    game.state.round = 10;
    game.state.stage_id = Some("act3autochess_m02".into());
    game.state.wave = json!({
        "templateId":null,"spawns":[],"routes":[{"start":[9,5],"end":[9,2]}],
        "extraRoutes":[],"timeLimit":60,"overrides":{},"entries":{},"actions":[]
    })
    .into();
    let piece = chess(&mut game, "chess_char_1_04_a");
    game.players[0].board.push(("9,4".into(), piece));
    game.recompute_player(0);
    game.state.phase = Phase::Lobby;
    let mut flow = Flow::new(game).unwrap();
    flow.game.state.phase = Phase::Prep;
    flow.finish_prep().unwrap();
    let base = flow.specs.remove(0);

    let base_hp = |key: &str| defs[key]["maxHp"].as_f64().unwrap();
    let keys = [NORMAL, DEVICE, HIT_COUNT_DEVICE, ECHO_DEVICE, EVENT];
    for round in [10usize, 15] {
        let mods = round_mods(&gd.enemy_scale(round as i32), false);
        let spawns: Vec<Value> = keys
            .iter()
            .enumerate()
            .map(|(i, key)| {
                json!({"time": 0.1 * i as f64, "enemyKey": key, "routeIndex": 0, "count": 1, "interval": 0,
                    "mods": mods, "actionIndex": i})
            })
            .collect();
        let field = FieldInput::new(
            Arc::new(base.header().clone()),
            base.seed(),
            Arc::new(base.players().to_vec()),
            Arc::new(spawns),
        );
        let mut battle = field.prepare(&pack).unwrap().build().unwrap();
        let mut seen = BTreeSet::new();
        for _ in 0..600 {
            battle.step().unwrap();
            let dump = battle.dump();
            for a in dump["actors"].as_array().unwrap() {
                let Some(key) = a["defId"].as_str() else {
                    continue;
                };
                if !keys.contains(&key) || !seen.insert(key.to_owned()) {
                    continue;
                }
                let (hp, atk) = effect_factors(&raw, key, round);
                let max_hp = a["computed"]["maxHp"].as_f64().unwrap();
                let want_hp = if key == NORMAL || key == EVENT {
                    base_hp(key) * hp
                } else {
                    // Hit counts are whole.
                    (base_hp(key) * hp).round().max(1.)
                };
                eprintln!(
                    "R{round} {key}: max hp {max_hp} (want {want_hp}), factors hp {hp} atk {atk}"
                );
                assert!(
                    close(max_hp, want_hp),
                    "R{round} {key} hp {max_hp} vs {want_hp}"
                );
                let got = a["computed"]["atk"].as_f64().unwrap();
                let want = defs[key]["atk"].as_f64().unwrap() * atk;
                eprintln!("R{round} {key}: atk {got} (want {want})");
                assert!(close(got, want), "R{round} {key} atk {got} vs {want}");
                let sc = gd.enemy_scale(round as i32);
                match key {
                    EVENT => assert_eq!((hp, atk), (1., 1.)),
                    NORMAL => {
                        assert!(close(hp, sc["hpMul"].as_f64().unwrap()));
                        assert!(close(atk, sc["atkMul"].as_f64().unwrap()));
                    }
                    _ => {
                        let want =
                            sc["hpMul"].as_f64().unwrap() / sc["supplyHpMul"].as_f64().unwrap();
                        assert!(close(hp, want), "R{round} {key} {hp} vs {want}");
                        assert!(close(atk, sc["atkMul"].as_f64().unwrap()));
                    }
                }
            }
            if seen.len() == keys.len() {
                break;
            }
        }
        assert_eq!(
            seen.len(),
            keys.len(),
            "R{round} spawned {seen:?}; fault {:?}",
            battle.fault()
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn solo_20_leader_keeps_its_pool_and_takes_the_attack_factor() {
    let (raw, pack, defs) = season_data();
    let modes = Modes::new(raw);
    let gd = modes.get("mode_single_20").unwrap();
    let round = gd.boss_round();
    let seat: Seat = serde_json::from_value(json!({"playerId": "p", "seat": 0})).unwrap();
    let mut game = Match::new(gd.clone(), MatchOptions { seed: 1014 }, vec![seat]).unwrap();
    game.state.round = round;
    game.state.stage_id = Some("act3autochess_m02".into());
    let piece = chess(&mut game, "chess_char_1_04_a");
    game.players[0].board.push(("9,4".into(), piece));
    game.recompute_player(0);
    game.plan_boss_waves();
    game.state.phase = Phase::Lobby;
    let mut flow = Flow::new(game).unwrap();
    flow.game.state.phase = Phase::Prep;
    flow.finish_prep().unwrap();
    let field = flow.specs.remove(0);
    let pool = field.header()["boss"]["poolHp"].as_f64().unwrap();
    let leader = field
        .spawns()
        .iter()
        .find(|s| s["tag"] == "boss")
        .expect("leader spawn");
    let key = leader["enemyKey"].as_str().unwrap().to_owned();
    let mut battle = field.prepare(&pack).unwrap().build().unwrap();
    for _ in 0..3000 {
        battle.step().unwrap();
        let dump = battle.dump();
        let Some(a) = dump["actors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["defId"] == key.as_str())
        else {
            continue;
        };
        let atk_mul = gd.enemy_scale(round)["atkMul"].as_f64().unwrap();
        // The leader level overrides the leader's base attack.
        let base_atk = field.header()["enemyOverrides"][&key]["stats"]["atk"]
            .as_f64()
            .unwrap_or_else(|| defs[&key]["atk"].as_f64().unwrap());
        let (hp, atk) = (
            a["computed"]["maxHp"].as_f64().unwrap(),
            a["computed"]["atk"].as_f64().unwrap(),
        );
        eprintln!(
            "R{round} leader {key}: max hp {hp} (pool {pool}), atk {atk} (base {base_atk} x {atk_mul})"
        );
        assert!(atk_mul > 2., "R{round} atkMul {atk_mul}");
        assert!(close(hp, pool), "leader hp {hp} vs pool {pool}");
        assert!(
            close(atk, base_atk * atk_mul),
            "leader atk {atk} vs {}",
            base_atk * atk_mul
        );
        return;
    }
    panic!("leader {key} never appeared; fault {:?}", battle.fault());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
// A one-seat leader field treats bounties as a normal battle does: the bounty units go among their
// host action's units and the action is re-timed.
fn solo_20_leader_field_inserts_bounties_into_the_host_action() {
    let (raw, pack, _) = season_data();
    let modes = Modes::new(raw);
    let gd = modes.get("mode_single_20").unwrap();
    for round in [gd.boss_round(), gd.hidden_round().unwrap()] {
        let seat: Seat = serde_json::from_value(json!({"playerId": "p", "seat": 0})).unwrap();
        let mut game = Match::new(gd.clone(), MatchOptions { seed: 1071 }, vec![seat]).unwrap();
        game.state.round = round;
        game.state.stage_id = Some("act3autochess_m02".into());
        let piece = chess(&mut game, "chess_char_1_04_a");
        game.players[0].board.push(("9,4".into(), piece));
        game.recompute_player(0);
        game.plan_boss_waves();
        let wave: crate::waves::Wave =
            serde_json::from_value(game.state.boss_waves[0]["wave"].clone()).unwrap();
        // The ground host: the first valid action in the N slot.
        let host = wave
            .actions
            .iter()
            .find(|a| a["valid"] == true && a["server"] != false && a["slot"] == "N")
            .unwrap_or_else(|| panic!("R{round} has no N host action"));
        let host_index = host["index"].as_u64().unwrap();
        let (start, window) = (
            host["time"].as_f64().unwrap(),
            host["window"].as_f64().unwrap(),
        );
        let card = crate::array(&gd.choices()["cards"]["bounty"])
            .iter()
            .find(|c| {
                c["payout"] == "kill"
                    && c["enemyKey"].as_str().is_some_and(|k| {
                        gd.enemy(k).is_some()
                            && !crate::waves::is_fly_key(&gd, k)
                            && !gd.inactive_enemies.contains(k)
                    })
            })
            .expect("a ground bounty card");
        let key = card["enemyKey"].as_str().unwrap().to_owned();
        let bounty = json!({"id":"bounty:1071","roundsLeft":2,"card":{"effectId":card["effectId"],"coin":card["coin"],
            "payout":"kill","rounds":2,"multiRound":true,"enemyKey":key,"count":card["count"]}});
        game.players[0].bounties.push(bounty.clone());
        let want = crate::waves::with_bounties(&gd, round, &wave, &[(std::slice::from_ref(&bounty), "p")]);
        // The preview lists the bounty where it walks in, and is still recognised as this wave.
        let view = crate::decision::after_action(&game, 0).unwrap();
        let rows = crate::array(&view["nextEnemies"]);
        assert_eq!(rows, crate::waves::preview_of(&want));
        let at = rows.iter().position(|r| r["source"] == "bounty").unwrap();
        assert!(rows[at + 1..].iter().any(|r| r["source"] == "wave" && r["enemyKey"] == host["key"]));
        let known = crate::waves::announced_wave(&gd, round, view["boss"].as_str(), rows).unwrap();
        assert_eq!(known.template_id, wave.template_id);
        assert_eq!(known.spawns, wave.spawns);
        let mut flow = Flow::new(game).unwrap();
        flow.game.state.phase = Phase::Prep;
        flow.finish_prep().unwrap();
        let field = flow.specs.remove(0);
        let got = field.spawns();
        for s in got {
            eprintln!(
                "R{round} spawn {} t={} n={} dt={} route={} action={} tag={}",
                s["enemyKey"],
                s["time"],
                s["count"],
                s["interval"],
                s["routeIndex"],
                s["actionIndex"],
                s["tag"]
            );
        }
        let timing = |s: &Value| {
            (
                s["enemyKey"].clone(),
                s["time"].as_f64().unwrap(),
                s["count"].clone(),
                s["routeIndex"].clone(),
            )
        };
        let mut a: Vec<_> = got.iter().map(timing).collect();
        let mut b: Vec<_> = want.iter().map(timing).collect();
        let order = |x: &(Value, f64, Value, Value), y: &(Value, f64, Value, Value)| {
            x.1.total_cmp(&y.1)
                .then_with(|| x.0.to_string().cmp(&y.0.to_string()))
        };
        a.sort_by(order);
        b.sort_by(order);
        assert_eq!(a, b, "R{round}: leader field spawns are the inserted plan");
        // The host action is split around the bounty run, inside its own window.
        let host_runs: Vec<_> = got
            .iter()
            .filter(|s| s["actionIndex"].as_u64() == Some(host_index) && s["tag"] != "bounty")
            .collect();
        let bounty_run = got
            .iter()
            .find(|s| s["tag"] == "bounty")
            .expect("bounty spawn");
        let bt = bounty_run["time"].as_f64().unwrap();
        assert!(
            host_runs.len() >= 2,
            "R{round}: host action not split: {host_runs:?}"
        );
        assert!(
            bt > start && bt < start + window,
            "R{round}: bounty at {bt}, host window {start}+{window}"
        );
        assert!(
            host_runs.iter().any(|s| s["time"].as_f64().unwrap() > bt),
            "R{round}: bounty after its host"
        );
        // Read the units' entry times off the battle.
        let mut battle = field.prepare(&pack).unwrap().build().unwrap();
        let mut seen = BTreeSet::new();
        let mut entries: Vec<(f64, String)> = Vec::new();
        let host_key = host["key"].as_str().unwrap().to_owned();
        let bounty_units = card["count"].as_u64().unwrap() as usize;
        let done = |entries: &[(f64, String)]| {
            let bounty = entries
                .iter()
                .filter(|e| e.1 == key)
                .map(|e| e.0)
                .collect::<Vec<_>>();
            bounty.len() == bounty_units
                && entries.iter().any(|e| e.1 == host_key && e.0 > bounty[0])
        };
        while !done(&entries) {
            battle.step().unwrap();
            let dump = battle.dump();
            let now = dump["time"].as_f64().unwrap();
            if now >= start + window + 10. {
                let keys: BTreeSet<_> = dump["actors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| a["defId"].to_string())
                    .collect();
                panic!(
                    "R{round}: no host unit after the bounty by t={now}; {entries:?} actors {keys:?} fault {:?}",
                    battle.fault()
                );
            }
            for a in dump["actors"].as_array().unwrap() {
                let k = a["defId"].as_str().unwrap_or_default();
                if (k == key || k == host_key) && seen.insert(a["id"].as_u64().unwrap()) {
                    entries.push((now, k.to_owned()));
                }
            }
        }
        eprintln!(
            "R{round} host {host_key} x{} at {start}+{window}; bounty {key} x{}",
            host["count"], card["count"]
        );
        for (t, k) in &entries {
            eprintln!("  t={t:.3} {k}");
        }
        // Battle time runs ahead of the spawn schedule by the field's opening; take it off the first unit.
        let first_planned = got
            .iter()
            .filter(|s| s["enemyKey"] == key.as_str() || s["enemyKey"] == host_key.as_str())
            .map(|s| s["time"].as_f64().unwrap())
            .fold(f64::INFINITY, f64::min);
        let opening = entries[0].0 - first_planned;
        let first_bounty = entries.iter().find(|e| e.1 == key).unwrap().0 - opening;
        eprintln!(
            "  opening {opening:.3}; bounty entered at schedule t={first_bounty:.3}, planned {bt}"
        );
        // Each intervening spawn yields one 50 ms leader frame.
        let preceding = got
            .iter()
            .flat_map(|s| {
                let t = s["time"].as_f64().unwrap();
                let dt = s["interval"].as_f64().unwrap();
                (0..s["count"].as_u64().unwrap()).map(move |n| t + n as f64 * dt)
            })
            .filter(|&t| t >= first_planned && t < bt)
            .count();
        let expected = bt + preceding as f64 * 0.05;
        assert!(
            (first_bounty - expected).abs() <= 0.05 + 1e-9,
            "R{round}: bounty entered at {first_bounty}, expected {expected}"
        );
        assert!(
            entries
                .iter()
                .any(|e| e.1 == host_key && e.0 > first_bounty),
            "R{round}: host units all before"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
// Combine both seats before inserting extra enemies and spacing out the spawns.
fn a_paired_leader_field_spreads_both_seats_bounties_with_the_host_action() {
    let (raw, _, _) = season_data();
    let gd = Modes::new(raw).get("mode_multi_abyss").unwrap();
    let round = gd.boss_round();
    let seats = (0..2)
        .map(|i| serde_json::from_value(json!({"playerId": format!("p{i}"), "seat": i})).unwrap())
        .collect();
    let mut game = Match::new(gd.clone(), MatchOptions { seed: 7 }, seats).unwrap();
    game.state.round = round;
    game.state.stage_id = Some("act3autochess_m02".into());
    game.plan_boss_waves();
    assert_eq!(game.state.boss_waves[0]["players"].as_array().unwrap().len(), 2);
    let wave: crate::waves::Wave =
        serde_json::from_value(game.state.boss_waves[0]["wave"].clone()).unwrap();
    let host = wave
        .actions
        .iter()
        .find(|a| a["valid"] == true && a["slot"] == "N")
        .unwrap();
    let bounty = [json!({"id":"b","card":{"effectId":"x","coin":1,"payout":"kill",
        "enemyKey":"enemy_1007_slime","count":1}})];
    let spawns = crate::waves::with_bounties(&gd, round, &wave, &[(&bounty, "p0"), (&bounty, "p1")]);
    let units = |tag: &str| -> Vec<(f64, String)> {
        spawns
            .iter()
            .filter(|s| s["actionIndex"] == host["index"] && (s["tag"] == "bounty") == (tag == "bounty"))
            .flat_map(|s| {
                let (t, dt) = (s["time"].as_f64().unwrap(), s["interval"].as_f64().unwrap());
                let owner = s["ownerPlayerId"].as_str().unwrap_or_default().to_owned();
                (0..s["count"].as_u64().unwrap()).map(move |n| (t + n as f64 * dt, owner.clone()))
            })
            .collect()
    };
    let (own, extra) = (units("own"), units("bounty"));
    assert_eq!(own.len() as u64, host["count"].as_u64().unwrap());
    assert_eq!(extra.iter().map(|u| u.1.as_str()).collect::<Vec<_>>(), ["p0", "p1"]);
    let mut times: Vec<_> = own.iter().chain(&extra).map(|u| u.0).collect();
    times.sort_by(f64::total_cmp);
    let start = host["time"].as_f64().unwrap();
    let step = host["window"].as_f64().unwrap() / times.len() as f64;
    for (n, t) in times.iter().enumerate() {
        assert!((t - start - n as f64 * step).abs() < 1e-6, "{times:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_leader_and_its_parts_are_due_as_the_schedule_starts() {
    let (raw, _, _) = season_data();
    let gd = Modes::new(raw).get("mode_single_20").unwrap();
    let mut rng = simcore_model::rng::Rng::new(1);
    let mut seen = 0;
    for boss in ["boss_9", "boss_10", "boss_16"] {
        let round = gd.hidden_round().unwrap();
        let wave = crate::waves::build_boss_wave(&gd, &mut rng, &json!({}), round, boss).unwrap();
        for s in wave.spawns.iter().filter(|s| s["tag"] == "boss" || s["tag"] == "part") {
            assert_eq!((s["time"].as_f64(), s["interval"].as_f64()), (Some(0.), Some(0.)), "{s}");
            seen += 1;
        }
    }
    assert!(seen >= 4);
}

/// Round effects for co-op ultimate. Devices receive no HP bonus.
const ABYSS_SCHEDULE: [&str; 15] = [
    "47", "43", "48", "43", "40", "43", "41", "49", "44", "42", "47", "40", "50", "51", "44",
];

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn coop_ultimate_rows_follow_the_schedule() {
    let raw = release().raw().clone();
    let gd = Modes::new(raw.clone()).get("mode_multi_abyss").unwrap();
    let round_list: BTreeSet<&str> = simcore_model::wave_content::ROUND_EFFECT_EXCLUDED
        .into_iter()
        .collect();
    let (mut hp, mut atk, mut supply) = (1., 1., 1.);
    for (i, id) in ABYSS_SCHEDULE.iter().enumerate() {
        for buff in raw["effects"][format!("aceffect_enemy_{id}")]["buffs"]
            .as_array()
            .unwrap()
        {
            let devices = excludes(buff) != round_list;
            if let Some(f) = buff["bb"]["atk"].as_f64() {
                assert!(!devices, "{id}");
                atk *= f;
            }
            if let Some(f) = buff["bb"]["max_hp"].as_f64() {
                hp *= f;
                if devices {
                    supply *= f;
                }
            }
        }
        let round = i as i32 + 1;
        let row = gd.enemy_scale(round);
        let got = |key: &str| row[key].as_f64().unwrap_or(1.);
        eprintln!("R{round}: hp {hp} atk {atk} supply {supply}; table {row}");
        assert!(
            close(got("hpMul"), hp),
            "R{round} hp {} vs {hp}",
            got("hpMul")
        );
        assert!(
            close(got("atkMul"), atk),
            "R{round} atk {} vs {atk}",
            got("atkMul")
        );
        assert!(
            close(got("supplyHpMul"), supply),
            "R{round} supplyHp {} vs {supply}",
            got("supplyHpMul")
        );
    }
}
