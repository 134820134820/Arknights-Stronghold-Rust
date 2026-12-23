//! The preview of a wave of which only the enemy types are known.
use super::*;
use crate::match_state::Match;
use std::collections::BTreeSet;

/// Visit every enemy pick the season allows for a round. A non-empty `visible` skips the picks that share no
/// type with it.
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

/// The wave a round fields for one pick, or its fixed template without one.
fn template_wave(
    gd: &GameData,
    round: i32,
    boss_id: Option<&str>,
    solo: bool,
    pick: Option<Value>,
) -> Wave {
    let boss = gd.is_leader_round(round);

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
            solo,
        )
        .expect("the leader's template was checked above")
    } else {
        build_normal_wave(gd, &mut rng, &factions, round)
    }
}

/// The route sets a seat's field can use, as `solo` flags for `build_boss_wave`. Ordinary rounds and solo modes have
/// one. A team's leader field holds a pair on the paired routes or a lone survivor on the solo routes.
fn preview_fields(gd: &GameData, round: i32, paired: Option<bool>) -> &'static [bool] {
    if gd.is_solo() || !gd.is_leader_round(round) {
        return &[true];
    }
    match paired {
        Some(true) => &[false],
        Some(false) => &[true],
        None => &[true, false],
    }
}

/// The one preview whose visible enemy types, bounties aside, are exactly `kinds`. It covers the whole field, a
/// partner's half included. `None` when no wave or more than one fits; with an unknown pairing both route sets
/// have to agree. The caller lists every type: a part of a set can be another wave's full set.
fn preview_from_kinds(
    gd: &GameData,
    round: i32,
    boss_id: Option<&str>,
    kinds: &[String],
    paired: Option<bool>,
) -> Option<Vec<Value>> {
    if kinds.is_empty()
        || kinds.iter().any(String::is_empty)
        || round < 1
        || round > gd.last_round() && gd.hidden_round() != Some(round)
    {
        return None;
    }
    if gd.is_leader_round(round) {
        boss_template(gd, round, boss_id?).ok()??;
    }
    let keys: Vec<_> = kinds.iter().map(String::as_str).collect();
    let known: BTreeSet<_> = keys.iter().copied().collect();
    let mut found = None;
    let fields = preview_fields(gd, round, paired);
    let mut visit = |pick, solo| {
        let wave = template_wave(gd, round, boss_id, solo, pick);
        let rows = preview_spawns(wave.spawns.iter());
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
        ambiguous = fields.iter().any(|&solo| visit(Some(pick.clone()), solo));
        ambiguous
    });
    if ambiguous || fields.iter().any(|&solo| visit(None, solo)) {
        None
    } else {
        found
    }
}

impl Match {
    /// The preview for the enemy types shown for this round. A training bounty may be listed among them; its type is
    /// set aside only when the full list fits no wave.
    pub fn observed_preview(
        &self,
        seat: usize,
        boss: Option<&str>,
        keys: &[String],
        paired: Option<bool>,
    ) -> Option<Vec<Value>> {
        let lookup = |k: &[String]| preview_from_kinds(&self.gd, self.state.round, boss, k, paired);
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

#[cfg(test)]
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kind_only_preview_never_selects_between_distinct_templates() {
    use simcore_season::Season;
    use std::collections::BTreeMap;
    let path = std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA to the season release");
    let season = Season::open(std::path::Path::new(&path)).unwrap();
    for mode in ["mode_single_20", "mode_multi_normal", "mode_multi_hard"] {
        let gd = season.modes.get(mode).unwrap();
        let mut total = [0, 0];
        for round in 1..=gd.hidden_round().unwrap_or(gd.last_round()) {
            let boss_round = gd.is_leader_round(round);
            let mut leaders = vec![None];
            if boss_round {
                leaders = entries(&gd.round_cfg(round).unwrap()["bossTemplates"])
                    .filter(|(k, _)| matches!(boss_template(&gd, round, k), Ok(Some(_))))
                    .map(|(k, _)| Some(k.as_str()))
                    .collect();
                assert!(!leaders.is_empty());
                assert!(preview_from_kinds(&gd, round, None, &["unknown".into()], None).is_none());
            }
            // A pair, a lone survivor and an unread pairing on co-op boss fields.
            let pairings: &[Option<bool>] = if boss_round && !gd.is_solo() {
                &[Some(true), Some(false), None]
            } else {
                &[None]
            };
            let mut stats = [0, 0];
            for &paired in pairings {
                let fields = preview_fields(&gd, round, paired);
                for &boss in &leaders {
                    let mut groups = BTreeMap::<Vec<String>, Vec<Vec<Value>>>::new();
                    let mut register = |pick: Option<Value>| {
                        for &solo in fields {
                            let wave = template_wave(&gd, round, boss, solo, pick.clone());
                            let rows = preview_spawns(wave.spawns.iter());
                            let keys = rows
                                .iter()
                                .filter(|r| r["source"] != "bounty")
                                .map(|r| r["enemyKey"].as_str().unwrap().to_owned())
                                .collect::<BTreeSet<_>>();
                            if !keys.is_empty() {
                                let alternatives =
                                    groups.entry(keys.into_iter().collect()).or_default();
                                if !alternatives.contains(&rows) {
                                    alternatives.push(rows);
                                }
                            }
                        }
                    };
                    for_each_pick(&gd, round, &[], |pick| {
                        register(Some(pick));
                        false
                    });
                    register(None);
                    for (keys, options) in groups {
                        let got = preview_from_kinds(&gd, round, boss, &keys, paired);
                        let at = format!("{mode} round {round} {boss:?} {paired:?} {keys:?}");
                        if options.len() == 1 {
                            assert_eq!(got.as_ref(), options.first(), "{at}");
                            stats[0] += 1;
                        } else {
                            assert!(got.is_none(), "ambiguous {at}");
                            stats[1] += 1;
                        }
                    }
                }
            }
            total[0] += stats[0];
            total[1] += stats[1];
        }
        assert!(total[0] > 0);
    }
}
