use crate::{
    flow::phases::{Boundary, Flow},
    match_state::{Match, MatchOptions, MatchRng},
    player_state::Seat,
    scheduler::DEFAULT_START,
};
use serde_json::{Map, Value, json};
use simcore::pack::Pack;
use simcore_season::Season;
use std::{
    fs,
    path::Path,
    sync::{Arc, OnceLock},
};

const MODES: [&str; 4] = [
    "mode_multi_funny",
    "mode_multi_normal",
    "mode_multi_hard",
    "mode_multi_abyss",
];
fn read_json(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

const OPTIONAL_TABLES: [&str; 4] = ["attackTiming", "skillBegin", "skillLayers", "bornDelay"];

pub fn load(root: &Path) -> Result<Season, String> {
    let mut raw = Map::new();
    for key in [
        "backups",
        "bands",
        "bonds",
        "bosses",
        "chess",
        "choices",
        "config",
        "effects",
        "enemies",
        "factions",
        "garrisons",
        "items",
        "stages",
        "tokens",
        "tuning",
        "waves",
    ] {
        raw.insert(
            key.into(),
            read_json(&root.join("season").join(format!("{key}.json")))?,
        );
    }
    let mut missing_optional = Vec::new();
    for key in OPTIONAL_TABLES {
        let p = root.join("season").join(format!("{key}.json"));
        if p.exists() {
            raw.insert(key.into(), read_json(&p)?);
        } else {
            missing_optional.push(key);
        }
    }
    if !missing_optional.is_empty() {
        eprintln!(
            "[simcore] notice: missing optional table(s): {} — replaced with default values/heuristics; behavior may differ slightly from the live client.",
            missing_optional.join(", ")
        );
    }
    if raw["config"]["version"]["id"] != Season::VERSION
        || MODES
            .iter()
            .any(|&m| !raw["config"]["modes"][m].is_object())
    {
        return Err("expected act3autochess@V3_1_1 with four multiplayer modes".into());
    }
    let path = root.join("battle.json");
    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut pack = Pack::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if pack.version() != Season::VERSION {
        return Err("battle pack version differs from season".into());
    }
    if let Some(table) = raw.get("bornDelay") {
        pack.apply_born_delays(table)?;
    }
    Ok(Season::new(Arc::new(Value::Object(raw)), Arc::new(pack)))
}

/// One virtual match, paused whenever an external seat must act.
pub struct Session {
    flow: Flow,
    pack: Arc<Pack>,
    legal: OnceLock<Vec<Value>>,
}

impl Session {
    pub fn reset(
        season: &Season,
        seed: u32,
        tier: usize,
        seats: usize,
        profiles: &[Value],
    ) -> Result<Self, String> {
        let mode = tier
            .checked_sub(1)
            .and_then(|i| MODES.get(i))
            .ok_or("tier must be 1..4")?;
        Self::reset_mode(season, seed, mode, seats, profiles)
    }

    pub fn reset_mode(
        season: &Season,
        seed: u32,
        mode: &str,
        seats: usize,
        profiles: &[Value],
    ) -> Result<Self, String> {
        if !(1..=4).contains(&seats) || profiles.len() > seats {
            return Err("expected 1..4 seats with at most one profile each".into());
        }
        if !MODES.contains(&mode) && !mode.starts_with("mode_single_") {
            return Err("expected a multiplayer or solo mode".into());
        }
        let gd = season.modes.get(mode, None)?;
        let solo = gd.is_solo();
        if solo && seats != 1 {
            return Err("solo modes require one seat".into());
        }
        let seats = (0..seats)
            .map(|i| {
                let profile = profiles.get(i).unwrap_or(&Value::Null);
                if !profile.is_object() && !profile.is_null()
                    || profile.as_object().is_some_and(|o| {
                        o.keys()
                            .any(|k| !matches!(k.as_str(), "diy" | "ops" | "loadout" | "notOwned"))
                    })
                    || ["diy", "ops", "loadout"]
                        .iter()
                        .any(|&k| !profile[k].is_null() && !profile[k].is_object())
                {
                    return Err("invalid seat profile");
                }
                Ok(Seat {
                    player_id: format!("p{i}"),
                    seat: i as i32,
                    name: None,
                    loadout: profile["loadout"].clone(),
                    ops: profile["ops"].clone(),
                    not_owned: profile["notOwned"].clone(),
                    diy: profile["diy"].clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut game = Match::new(
            gd,
            MatchOptions {
                seed,
                solo,
                version: Some(Season::VERSION.into()),
                now: Some(DEFAULT_START),
                ..Default::default()
            },
            seats,
        )?;
        game.restrict_shop_during_offers = true;
        let mut session = Self {
            flow: Flow::new(game)?,
            pack: season.pack.clone(),
            legal: OnceLock::new(),
        };
        session.advance()?;
        Ok(session)
    }

    fn advance(&mut self) -> Result<(), String> {
        loop {
            match self.flow.advance()? {
                Boundary::Battle(_) => {
                    self.flow.fight(&self.pack)?;
                }
                Boundary::Result(result) if result["reason"] == "error" => {
                    return Err("match ended with a rule error".into());
                }
                _ => return Ok(()),
            }
        }
    }

    pub fn done(&self) -> bool {
        self.flow.game.state.ended
    }
    pub fn result(&self) -> Option<&Value> {
        self.done().then_some(&self.flow.result)
    }
    pub fn decision(&self) -> Option<crate::flow::phases::Decision> {
        self.flow.decision
    }
    pub fn legal_actions(&self) -> &[Value] {
        self.legal.get_or_init(|| {
            self.decision()
                .map_or_else(Vec::new, |d| crate::interface::actions(&self.flow, d))
        })
    }
    pub fn observe(&self) -> Value {
        self.observe_with_legal(true)
    }
    pub fn observe_with_legal(&self, include_legal: bool) -> Value {
        let m = &self.flow.game;
        let decision = self
            .decision()
            .map(|d| json!({"id":d.id,"seat":d.seat,"kind":format!("{:?}",d.kind)}));
        let mut view = json!({"done":self.done(),"decision":decision,"result":self.result(),
               "state":{"match":m.state,"players":m.players,"pool":m.pool.snapshot(),"itemDebt":m.item_pool.debt(),"time":m.clock.now()}});
        if include_legal {
            view["legal"] = json!(self.legal_actions());
        }
        view
    }

    pub fn step(&mut self, id: u64, action: &Value) -> Result<(), String> {
        use crate::flow::phases::DecisionKind;
        let d = self
            .decision()
            .filter(|d| d.id == id)
            .ok_or("stale decision id")?;
        if !crate::interface::canonical_action(&self.flow, d, action) {
            return Err("illegal action".into());
        }
        let cmd = action[0].as_str().unwrap();
        // These prep operations either reject before mutation or finish at the same seat's next decision.
        if d.kind == DecisionKind::Prep
            && matches!(
                cmd,
                "move"
                    | "sell"
                    | "freeze"
                    | "refresh"
                    | "levelUp"
                    | "pickReward"
                    | "pickCommand"
                    | "pickPersonalChoice"
                    | "destroy"
                    | "unequip"
            )
        {
            self.flow.step(id, action)?;
            self.legal.take();
            return Ok(());
        }
        // Scripted operations and phase transitions can fail after changing game state.
        let mut next = self.clone_for_trial(None);
        next.flow.step(id, action)?;
        next.advance()?;
        *self = next;
        Ok(())
    }

    /// None continues the original RNG streams. A seed replaces future draws in the fork.
    pub fn clone_for_trial(&self, seed: Option<u32>) -> Self {
        let mut flow = self.flow.clone();
        if let Some(seed) = seed {
            flow.game.state.seed = seed;
            flow.game.rng = MatchRng::new(seed);
        }
        Self {
            flow,
            pack: self.pack.clone(),
            legal: OnceLock::new(),
        }
    }
}

pub fn battle(pack: &Pack, spec: &Value) -> Result<Value, String> {
    let mut battle = simcore::engine::Battle::prepare(spec, pack)?.build()?;
    while battle.result().is_none() && battle.tick() < crate::fields::HARD_CAP_TICKS {
        battle.step()?;
    }
    if battle.result().is_none() {
        battle.force_end("timeout");
    }
    let frames = battle.tick();
    let settlement = battle
        .take_settlement()
        .ok_or("battle ended without settlement")?;
    let mut leaks = 0;
    let mut damage = 0.;
    for (id, row) in settlement.ordered_seats() {
        leaks += settlement.result.leaks(id);
        damage += row["damageDealt"].as_f64().unwrap_or(0.);
    }
    let cleared = settlement.result.cleared();
    let result = settlement.result.recording();
    let victory = cleared
        && result["bossHpLeft"]
            .as_f64()
            .map_or(leaks == 0, |hp| hp <= 0.);
    Ok(json!({"victory":victory,"leaks":leaks,"damage":damage,"frames":frames,"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{flow::phases::DecisionKind, gamedata::GameData, match_state::Phase};

    #[test]
    fn direct_steps_preserve_the_decision_on_error_and_need_no_action_list() {
        let gd = GameData::new(Arc::new(json!({})), "");
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut flow =
            Flow::new(Match::new(Arc::new(gd), MatchOptions::default(), vec![seat]).unwrap())
                .unwrap();
        flow.game.state.phase = Phase::Prep;
        flow.request(0, DecisionKind::Prep);
        let mut s = Session {
            flow,
            legal: OnceLock::new(),
            pack: Arc::new(
                Pack::parse(br#"{"format":2,"version":"test","defs":[],"stages":{},"effect":{}}"#)
                    .unwrap(),
            ),
        };
        let id = s.decision().unwrap().id;
        let before = s.observe_with_legal(false);
        assert!(before.get("legal").is_none());
        for action in [
            json!(["setReady", true]),
            json!(["buy", 99]),
            json!(["freeze", 0]),
            json!(["move",99,{"area":"hand","idx":0}]),
        ] {
            assert!(s.step(id, &action).is_err());
            assert_eq!(s.observe_with_legal(false), before);
        }
        assert!(s.legal.get().is_none());
        s.step(id, &json!(["freeze"])).unwrap();
        assert!(s.flow.game.players[0].shop.frozen);
        assert!(s.legal.get().is_none());
        assert!(s.observe()["legal"].is_array());
    }
}
