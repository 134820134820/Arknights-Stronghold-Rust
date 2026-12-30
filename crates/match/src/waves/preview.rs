//! Wave previews and enemy counts by round.
use super::*;
#[cfg(test)]
use std::collections::BTreeMap;
fn for_each_pick(
    gd: &GameData,
    round: i32,
    visible: &[&str],
    mut visit: impl FnMut(Value) -> bool,
) {
    let keys = |list: &Value| -> Vec<String> {
        array(list)
            .iter()
            .filter_map(|v| v.as_str().or_else(|| v["key"].as_str()))
            .filter(|k| gd.enemy(k).is_some())
            .map(str::to_owned)
            .collect()
    };
    let half = round <= first_half_max(gd);
    for (first_half, strict) in [(half, true), (!half, false)] {
        for (key, e) in entry_list(gd) {
            if truthy(&e["firstHalf"]) != first_half
                || gd.enemy(key).is_none()
                || (strict && gd.inactive_enemies.contains(key))
            {
                continue;
            }
            let n = keys(&e["N"]);
            let el = keys(&e["E"]);
            let ns: Vec<Option<&String>> = if n.is_empty() {
                vec![None]
            } else {
                n.iter().map(Some).collect()
            };
            let es: Vec<Option<&String>> = if el.is_empty() {
                vec![None]
            } else {
                el.iter().map(Some).collect()
            };
            if !visible.is_empty()
                && !visible.contains(&key)
                && !n.iter().chain(&el).any(|v| visible.contains(&v.as_str()))
            {
                continue;
            }
            for normal in &ns {
                for elite in &es {
                    let fly = e["fly"].as_bool().unwrap_or_else(|| is_fly_key(gd, key));
                    let pick = json!({"round":round,"type":e["type"],"key":key,"normal":normal,"elite":elite,
                        "fly":fly,"firstHalf":first_half});
                    if visit(pick) {
                        return;
                    }
                }
            }
        }
    }
}

fn template_wave(
    gd: &GameData,
    round: i32,
    boss_id: Option<&str>,
    pick: Option<Value>,
) -> Wave {
    let boss = round == gd.boss_round() || gd.hidden_round() == Some(round);

    let mut picks = vec![Value::Null; round.max(0) as usize + 1];
    if let Some(p) = pick {
        picks[round.max(0) as usize] = p;
    }
    let factions = json!({ "picks": picks });
    let mut rng = Rng::new(1);
    if boss {
        build_boss_wave(
            gd,
            &mut rng,
            &factions,
            round,
            boss_id.unwrap_or_default(),
        )
        .expect("the leader's template was checked above")
    } else {
        build_normal_wave(gd, &mut rng, &factions, round)
    }
}

/// The wave whose enemies are exactly the announced ones: the same number of each kind at each gate, bounties apart.
#[cfg(test)]
pub(crate) fn announced_wave(
    gd: &GameData,
    round: i32,
    boss_id: Option<&str>,
    preview: &[Value],
) -> Option<Wave> {
    if round < 1 || round > gd.last_round() && gd.hidden_round() != Some(round) {
        return None;
    }
    if round == gd.boss_round() || gd.hidden_round() == Some(round) {
        boss_template(gd, round, boss_id?).ok()??;
    }
    let totals = |rows: &[Value]| {
        let mut totals = BTreeMap::new();
        for r in rows.iter().filter(|r| r["source"] != "bounty" && r["tag"] != "bounty") {
            let kind = (r["enemyKey"].as_str()?.to_owned(), r["gate"].as_str()?.to_owned());
            *totals.entry(kind).or_insert(0.) += r["count"].as_f64()?;
        }
        Some(totals)
    };
    let announced = totals(preview).filter(|t| !t.is_empty())?;
    let keys: Vec<_> = announced.keys().map(|(key, _)| key.as_str()).collect();
    let matches = |w: &Wave| totals(&preview_of(&w.spawns)).as_ref() == Some(&announced);
    let mut result = None;
    for_each_pick(gd, round, &keys, |pick| {
        let wave = template_wave(gd, round, boss_id, Some(pick));
        if !matches(&wave) {
            return false;
        }
        result = Some(wave);
        true
    });
    result.or_else(|| {
        let fixed = template_wave(gd, round, boss_id, None);
        matches(&fixed).then_some(fixed)
    })
}

/// Match the complete set of visible enemy types for the field, including the partner’s half. Require a unique match.
pub(super) fn preview_from_kinds(
    gd: &GameData,
    round: i32,
    boss_id: Option<&str>,
    kinds: &[String],
) -> Option<Vec<Value>> {
    use std::collections::BTreeSet;
    if kinds.is_empty()
        || kinds.iter().any(String::is_empty)
        || round < 1
        || round > gd.last_round() && gd.hidden_round() != Some(round)
    {
        return None;
    }
    if round == gd.boss_round() || gd.hidden_round() == Some(round) {
        boss_template(gd, round, boss_id?).ok()??;
    }
    let keys: Vec<_> = kinds.iter().map(String::as_str).collect();
    let known: BTreeSet<_> = keys.iter().copied().collect();
    let mut found = None;
    let mut visit = |pick| {
        let wave = template_wave(gd, round, boss_id, pick);
        let rows = preview_of(&wave.spawns);
        let visible: BTreeSet<_> = rows
            .iter()
            .filter(|r| r["source"] != "bounty")
            .filter_map(|r| r["enemyKey"].as_str())
            .collect();
        if visible != known {
            return false;
        }
        if let Some(previous) = &found {
            return previous != &rows;
        }
        found = Some(rows);
        false
    };
    let mut ambiguous = false;
    for_each_pick(gd, round, &keys, |pick| {
        ambiguous = visit(Some(pick));
        ambiguous
    });
    if ambiguous || visit(None) {
        None
    } else {
        found
    }
}

#[cfg(test)]
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kind_only_preview_never_selects_between_distinct_templates() {
    use simcore_season::Season;
    use std::collections::BTreeSet;
    let path = std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA");
    let season = Season::open(std::path::Path::new(&path)).unwrap();
    for mode in ["mode_single_20", "mode_multi_normal", "mode_multi_hard"] {
        let gd = season.modes.get(mode).unwrap();
        let mut total = [0, 0];
        for round in 1..=gd.hidden_round().unwrap_or(gd.last_round()) {
            let boss_round = round == gd.boss_round() || gd.hidden_round() == Some(round);
            let mut leaders = vec![None];
            if boss_round {
                leaders = entries(&gd.round_cfg(round).unwrap()["bossTemplates"])
                    .filter(|(k, _)| matches!(boss_template(&gd, round, k), Ok(Some(_))))
                    .map(|(k, _)| Some(k.as_str()))
                    .collect();
                assert!(!leaders.is_empty());
                assert!(preview_from_kinds(&gd, round, None, &["unknown".into()]).is_none());
            }
            let mut stats = [0, 0];
            for &boss in &leaders {
                let mut groups = BTreeMap::<Vec<String>, Vec<Vec<Value>>>::new();
                let mut register = |pick: Option<Value>| {
                    let rows = preview_of(&template_wave(&gd, round, boss, pick).spawns);
                    let keys = rows
                        .iter()
                        .filter(|r| r["source"] != "bounty")
                        .map(|r| r["enemyKey"].as_str().unwrap().to_owned())
                        .collect::<BTreeSet<_>>();
                    if !keys.is_empty() {
                        let alternatives = groups.entry(keys.into_iter().collect()).or_default();
                        if !alternatives.contains(&rows) {
                            alternatives.push(rows);
                        }
                    }
                };
                for_each_pick(&gd, round, &[], |pick| {
                    register(Some(pick));
                    false
                });
                register(None);
                for (keys, options) in groups {
                    let got = preview_from_kinds(&gd, round, boss, &keys);
                    let at = format!("{mode} round {round} {boss:?} {keys:?}");
                    if options.len() == 1 {
                        assert_eq!(got.as_ref(), options.first(), "{at}");
                        assert!(announced_wave(&gd, round, boss, &options[0]).is_some());
                        stats[0] += 1;
                    } else {
                        assert!(got.is_none(), "ambiguous {at}");
                        stats[1] += 1;
                    }
                }
            }
            eprintln!(
                "{mode} round {round}: unique {}, ambiguous {}",
                stats[0], stats[1]
            );
            total[0] += stats[0];
            total[1] += stats[1];
        }
        assert!(total[0] > 0);
        eprintln!("{mode} total: unique {}, ambiguous {}", total[0], total[1]);
    }
}

#[cfg(test)]
#[test]
fn a_leader_wave_is_recognised_by_its_enemies_whatever_times_the_preview_lists() {
    let enemy = json!({"stats":{"maxHp":1000,"atk":100,"def":0,"res":0,"motion":"WALK"},"isFlyEnemy":false});
    let gd = GameData::new(
        std::sync::Arc::new(json!({
            "enemies": {"tpl_n": enemy, "echo": enemy, "pipe": enemy, "grunt": enemy, "brute": enemy},
            "factions": {"templateSlots": {"N": "tpl_n"}, "entries": {
                "grunt": {"key":"grunt","type":"A","firstHalf":true,"N":["grunt"],"E":[]},
                "brute": {"key":"brute","type":"B","firstHalf":true,"N":["brute"],"E":[]}}},
            "bosses": {"boss_1": {"enemyKey":"pipe"}},
            "waves": {"w": {"routes": [{"start":[3,9],"end":[9,2]}], "spawns": [
                {"key":"pipe","tag":"boss","time":1,"count":1,"interval":0,"routeIndex":0},
                {"key":"echo","time":0,"count":2,"interval":0,"routeIndex":0},
                {"key":"tpl_n","time":3,"count":5,"interval":2,"routeIndex":0}]}},
            "config": {"modes": {"m": {"bossRound":1,"rounds": {"1": {"bossTemplates":{"boss_1":"w"}}}}}}
        })),
        "m",
    );
    let find = |rows: &[Value]| announced_wave(&gd, 1, Some("boss_1"), rows);
    let row = |key: &str, count: f64, t: f64| json!({"enemyKey":key,"count":count,"gate":"lower","t":t,"source":"wave","tag":null});
    // The leader is listed one second after its echoes; a bounty splits the group in two.
    let rows = [row("echo", 2., 0.), row("pipe", 1., 1.), row("grunt", 2., 3.),
        json!({"enemyKey":"brute","count":1,"gate":"lower","t":5,"source":"bounty","tag":"bounty"}), row("grunt", 3., 7.)];
    let wave = find(&rows).unwrap();
    let kinds: Vec<_> = wave.spawns.iter().map(|s| s["enemyKey"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"grunt") && !kinds.contains(&"brute"), "{kinds:?}");
    // The wave keeps its own schedule.
    assert_eq!(wave.spawns.iter().find(|s| s["enemyKey"] == "grunt").unwrap()["time"], 3.);
    // Another number, gate or kind is another wave.
    for (field, value) in [("count", json!(3)), ("gate", json!("upper")), ("enemyKey", json!("pipe"))] {
        let mut other = rows.clone();
        other[0][field] = value;
        assert!(find(&other).is_none(), "{field}");
    }
    assert!(find(&rows[1..]).is_none());
    assert!(find(&rows[3..4]).is_none());
}

#[cfg(test)]
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_wave_of_the_season_is_told_apart_by_its_enemies() {
    use simcore_season::Season;
    let path = std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA");
    let season = Season::open(std::path::Path::new(&path)).unwrap();
    let mut seen = 0;
    for mode in ["mode_single_20", "mode_multi_normal", "mode_multi_hard", "mode_multi_abyss"] {
        let gd = season.modes.get(mode).unwrap();
        for round in 1..=gd.hidden_round().unwrap_or(gd.last_round()) {
            let leaders: Vec<_> = if gd.is_leader_round(round) {
                entries(&gd.round_cfg(round).unwrap()["bossTemplates"])
                    .filter(|(k, _)| matches!(boss_template(&gd, round, k), Ok(Some(_))))
                    .map(|(k, _)| Some(k.as_str()))
                    .collect()
            } else {
                vec![None]
            };
            for boss in leaders {
                for_each_pick(&gd, round, &[], |pick| {
                    let wave = template_wave(&gd, round, boss, Some(pick));
                    let rows = preview_of(&wave.spawns);
                    if !rows.is_empty() {
                        let known = announced_wave(&gd, round, boss, &rows).unwrap();
                        assert_eq!(known.spawns, wave.spawns, "{mode} round {round} {boss:?}");
                        seen += 1;
                    }
                    false
                });
            }
        }
    }
    assert!(seen > 0);
}

#[cfg(test)]
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_seat_adds_its_whole_field_to_the_leader_counter() {
    use crate::{
        match_state::{Match, MatchOptions},
        player_state::Seat,
    };
    use simcore_season::Season;
    let path = std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA");
    let season = Season::open(std::path::Path::new(&path)).unwrap();
    let elem = "enemy_9007_acelem";
    let (echo, boar) = ("enemy_9023_acdums", "enemy_1209_sfden_2");
    let seen: &[(&str, i32, &str, usize, &[&str], f64)] = &[
        ("mode_multi_normal", 14, "boss_3", 3, &["enemy_9021_acduml", "enemy_1381_winman", boar, echo], 55.),
        ("mode_multi_normal", 15, "boss_9", 3, &["enemy_9017_achunt_2", "enemy_1043_zomsbr", elem], 115.),
        ("mode_multi_normal", 15, "boss_9", 4, &["enemy_9017_achunt_2", "enemy_1433_dsbasi_2", elem], 41.),
        ("mode_multi_hard", 15, "boss_16", 4, &["enemy_9037_aceel_2", "enemy_1288_duskls", elem], 73.),
        ("mode_multi_abyss", 14, "boss_3", 4, &["enemy_9021_acduml", "enemy_1166_dusbr_2", boar, echo], 81.),
        ("mode_multi_abyss", 15, "boss_9", 4, &["enemy_9017_achunt_2", "enemy_1071_dftman", elem], 153.),
    ];
    for &(mode, round, boss, alive, kinds, total) in seen {
        let gd = season.modes.get(mode).unwrap();
        let kinds: Vec<_> = kinds.iter().map(|k| k.to_string()).collect();
        let rows = preview_from_kinds(&gd, round, Some(boss), &kinds).unwrap();
        let field: f64 = rows.iter().map(|r| number(&r["count"])).sum();

        let seats: Vec<Seat> = (0..4)
            .map(|i| serde_json::from_value(json!({"playerId": format!("p{i}"), "seat": i})).unwrap())
            .collect();
        let mut game = Match::new(gd.clone(), MatchOptions { seed: 7 }, seats).unwrap();
        for ps in game.players.iter_mut().skip(alive) {
            ps.alive = false;
        }
        game.state.round = round;
        game.state.boss_id = Some(boss.into());
        game.state.hidden_boss_id = Some(boss.into());
        assert_eq!(game.enemy_counter(field), total, "{mode} round {round} {boss} {kinds:?}");
        game.plan_boss_waves();
        let groups = array(&game.state.boss_waves);
        let sizes: Vec<_> = groups.iter().map(|g| array(&g["players"]).len()).collect();
        assert_eq!(sizes, if alive == 3 { [2, 1] } else { [2, 2] });
        for part in ["templateId", "spawns", "routes", "overrides"] {
            assert_eq!(groups[0]["wave"][part], groups[1]["wave"][part], "{mode} round {round} {part}");
        }

        // Both leaders come to every field while a pair is left, one to the last seat's.
        for (left, first_group) in [(alive, 2), (1, 1)] {
            for ps in game.players.iter_mut().skip(left) {
                ps.alive = false;
            }
            game.plan_boss_waves();
            for spec in game.start_final_assault(round == 15).unwrap() {
                assert_eq!(spec.header()["boss"]["firstGroup"], first_group);
            }
        }
    }
}

impl crate::match_state::Match {
    /// The total on the enemy counter of a battle with `field` enemies in each seat's preview, bounties apart.
    /// A leader battle counts every living seat's whole field at once, and the leader itself only once.
    pub fn enemy_counter(&self, field: f64) -> f64 {
        let round = self.state.round;
        if round == self.gd.boss_round() || Some(round) == self.gd.hidden_round() {
            self.alive_players().count() as f64 * (field - 1.) + 1.
        } else {
            field
        }
    }

    /// Never discard a type from an already conclusive preview.
    pub fn observed_preview(
        &self,
        seat: usize,
        boss: Option<&str>,
        keys: &[String],
    ) -> Option<Vec<Value>> {
        let lookup = |k: &[String]| preview_from_kinds(&self.gd, self.state.round, boss, k);
        lookup(keys).or_else(|| {
            let rest: Vec<_> = keys
                .iter()
                .filter(|id| {
                    !self.players[seat].bounties.iter().any(|b| {
                        b["card"]["coin"].as_f64() == Some(0.)
                            && b["card"]["enemyKey"] == id.as_str()
                    })
                })
                .cloned()
                .collect();
            if rest.len() == keys.len() {
                None
            } else {
                lookup(&rest)
            }
        })
    }
}
