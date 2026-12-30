use super::*;
use serde::Serialize;
use simcore_match::{match_state::{MatchRng, Phase}, player_state::PlayerState};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Book {
    schema: u8,
    cold: bool,
    pub game_id: String,
    pub mode: String,
    pub seats: usize,
    pub seat: usize,
    pub account: Value,
    pub round: i32,
    pub prepared: bool,
    pub settled: bool,
    pub unknown: std::collections::BTreeSet<String>,
    pub enemy_total: Option<f64>,
    // Teammates' bounties, which this seat cannot see, add to the total.
    #[serde(default)]
    team_battle: bool,
    pub visible: Value,
    // Variable paths still behind a draft, battle, or another overlay.
    pub unread: std::collections::BTreeSet<String>,
    pub player: PlayerState,
    uid: u64,
    last: Vec<(String, Value)>,
    #[serde(default)]
    team_lp: Option<f64>,
    pub context: Value,
}

pub(super) fn defer_layers(
    player: &mut PlayerState,
    old: &PlayerState,
    unknown: &mut std::collections::BTreeSet<String>,
    paths: std::collections::BTreeSet<String>,
) {
    for path in paths {
        if let Some(id) = path.strip_prefix("/self/bonds/") {
            if let Some(n) = old.layers.get(id) {
                player.layers.insert(id.into(), *n);
            } else {
                player.layers.remove(id);
            }
            unknown.insert(path);
        }
    }
}

/// State under `/hidden` on which the possible rolls disagree keeps the value from before the action.
pub(super) fn keep_known(
    player: &mut PlayerState,
    old: &PlayerState,
    paths: &std::collections::BTreeSet<String>,
) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let text = |e: serde_json::Error| e.to_string();
    let mut now = serde_json::to_value(&*player).map_err(text)?;
    let old = serde_json::to_value(old).map_err(text)?;
    for path in paths.iter().filter_map(|p| p.strip_prefix("/hidden")) {
        let (parent, key) = path.rsplit_once('/').ok_or("invalid hidden path")?;
        let Some(Value::Object(row)) = now.pointer_mut(parent) else {
            continue;
        };
        match old.pointer(path) {
            Some(value) => row.insert(key.into(), value.clone()),
            None => row.shift_remove(key),
        };
    }
    *player = serde_json::from_value(now).map_err(text)?;
    Ok(())
}

impl Book {
    pub(super) fn has_inventory(&self) -> bool {
        self.prepared || !self.cold
    }

    pub fn restore(snapshot: &str, game_id: &str, season: &Season) -> Result<Self, String> {
        let b: Self = serde_json::from_str(snapshot).map_err(|e| e.to_string())?;
        if b.schema != 3 || b.game_id != game_id || b.player.seat != b.seat as i32 {
            return Err("snapshot identity or schema mismatch".into());
        }
        b.game(season)?;
        Ok(b)
    }
    pub fn capture(
        id: &str,
        seat: usize,
        game: &Match,
        account: Value,
        context: Value,
        unknown: std::collections::BTreeSet<String>,
        prepared: bool,
        cold: bool,
    ) -> Self {
        Self {
            schema: 3,
            cold,
            game_id: id.into(),
            mode: game.state.mode_id.clone(),
            seats: game.players.len(),
            seat,
            round: game.state.round,
            prepared,
            settled: false,
            unknown,
            enemy_total: None,
            team_battle: false,
            visible: Value::Null,
            unread: Default::default(),
            account,
            context,
            player: game.players[seat].clone(),
            uid: game.state.uid_seq,
            last: game.state.last_results.clone(),
            team_lp: game.state.team_lp,
        }
    }
    fn install(&self, game: &mut Match) {
        let mut ps = self.player.clone();
        ps.diy_records = game.players[self.seat].diy_records.clone();
        game.players[self.seat] = ps;
        game.state.uid_seq = self.uid;
        game.state.last_results = self.last.clone();
        game.state.team_lp = self.team_lp;
        game.recount_pools();
    }
    fn game(&self, season: &Season) -> Result<Match, String> {
        let mut game = observed_game(
            season,
            &self.mode,
            self.seats,
            self.seat,
            &self.context,
            Some(self.account.clone()),
        )?;
        self.install(&mut game);
        Ok(game)
    }
    pub fn record(&mut self, game: &Match) {
        self.player = game.players[self.seat].clone();
        self.uid = game.state.uid_seq;
        self.last = game.state.last_results.clone();
        self.team_lp = game.state.team_lp;
    }
    /// Whether a battle of this round can show such a total on its enemy counter.
    pub fn explains_total(&self, seen: &Value) -> bool {
        self.enemy_total.is_none_or(|n| {
            let seen = seen.as_f64();
            seen == Some(n) || self.team_battle && seen.is_some_and(|seen| seen > n)
        })
    }
    pub fn finish(&mut self, season: &Season) -> Result<(), String> {
        let mut game = self.game(season)?;
        game.state.phase = Phase::Prep;
        let frame = decision::view(&game, self.seat, DecisionKind::Prep)?;
        let reading = Reading {
            game,
            frame,
            game_id: self.game_id.clone(),
            seat: self.seat,
            kind: DecisionKind::Prep,
            bonds_unread: self.unread.contains("/self/bonds"),
        };
        *self = reading
            .confirm(
                &json!(["end"]),
                &json!({"battle":true,"round":self.round}),
                self,
                &[],
            )?
            .map_err(|_| "could not recover end")?;
        Ok(())
    }
    fn unread_survivors(
        &mut self,
        game: &Match,
        result: &Value,
        victory: Option<bool>,
    ) -> Result<(), String> {
        let (units, temp) = (&result["unitsEnd"], &result["tempLayerGains"]);
        if units.is_array() && temp.is_object() {
            return Ok(());
        }
        let mut least = result.clone();
        if !least["leaked"].is_array() {
            least["leaked"] = json!([]);
        }
        let mut most = least.clone();
        if !units.is_array() {
            let board = game.players[self.seat].board.iter();
            most["unitsEnd"] = board.map(|(_, p)| json!({"defId":p.id,"alive":true})).collect();
        }
        if !temp.is_object() {
            // A battle gives layers, temporary ones too, to active bonds only.
            let bonds = game.players[self.seat].bonds.iter();
            let raised = bonds.filter(|(id, bond)| bond.active && !game.gd.no_stack(id));
            most["tempLayerGains"] = raised.map(|(id, _)| (id.clone(), json!(999))).collect();
        }
        let settle = |result: Value| {
            let mut game = game.clone();
            game.settle_observed(self.seat, result, victory.or(Some(false)))?;
            Ok::<_, String>(game)
        };
        let (least, most) = (settle(least)?, settle(most)?);
        projection::varied_layers(&least, &most, self.seat, &mut self.unknown);
        projection::varied(
            &decision::after_action(&least, self.seat)?,
            &decision::after_action(&most, self.seat)?,
            "",
            &mut self.unread,
        );
        Ok(())
    }
    pub fn battle(
        &mut self,
        season: &Season,
        round: i32,
        mut result: Value,
        victory: Option<bool>,
    ) -> Result<(), String> {
        if !self.player.ready || self.settled || round != self.round {
            return Err("battle requires this round's confirmed end".into());
        }
        let mut game = self.game(season)?;
        if !result.is_object() {
            return Err("expected battle facts".into());
        }
        let missing = result.get("leaks") == Some(&Value::Null);
        let life = if game.gd.is_leader_round(round) { "/teamLp" } else { "/self/lp" };
        if missing || !result["layerGains"].is_object() {
            // Keep a dormant bond’s balance unresolved until its layers are visible again.
            let raised = self.player.bonds.iter().filter(|(_, bond)| bond.active);
            self.unknown.extend(
                raised
                    .filter(|(id, _)| !game.gd.no_stack(id))
                    .map(|(id, _)| format!("/self/bonds/{id}")),
            );
        }
        self.unread_survivors(&game, &result, victory)?;
        if missing {
            if result.get("leaked").is_some() {
                return Err("supply leaks or leaked".into());
            }
            self.unknown.extend(
                [
                    "/lastBattle",
                    "/self/perfectStreak",
                    "/self/pendingFunds",
                    life,
                ]
                .map(String::from),
            );
            self.unread.extend(
                ["/self/bonds", "/self/board", "/self/hand", "/self/temp"].map(String::from),
            );
            game.expire_observed_bounties(self.seat);
            game.state.last_results.clear();
            self.record(&game);
            self.settled = true;
            return Ok(());
        }
        if let Some(n) = result.get("leaks") {
            let n = n
                .as_u64()
                .filter(|&n| n <= 10000)
                .ok_or("invalid leak count")?;
            if result.get("leaked").is_some() {
                return Err("supply leaks or leaked".into());
            }
            result["leaked"] = json!(vec![json!({}); n as usize]);
        }
        if !result["leaked"].is_array() {
            return Err("missing leak result".into());
        }
        // Read back shared life after a leader battle.
        if game.needs_team_lp_readback()
            || round == game.gd.boss_round()
            || Some(round) == game.gd.hidden_round()
        {
            self.unknown.insert(life.into());
        }
        self.unknown.remove("/lastBattle");
        if self.unknown.contains("/activeBounties")
            || (!result["coins"].is_number()
                && (game.needs_team_lp_readback()
                    || game.meets_ducks(self.seat)
                    || self.player.bounties.iter().any(|b| {
                        b["card"]["payout"] == "kill"
                            && b["card"]["coin"].as_f64().unwrap_or_default() > 0.
                    })))
        {
            self.unknown.insert("/self/pendingFunds".into());
        }
        if !result["layerGains"].is_object() {
            self.unread.insert("/self/bonds".into());
        }
        let base = game;
        let mut alts = projection::rolls(&base, self.seat, |mut game| {
            game.settle_observed(self.seat, result.clone(), victory)?;
            Ok(game)
        })?;
        let mut game = alts.remove(0);
        if game.state.round != game.gd.boss_round()
            && Some(game.state.round) != game.gd.hidden_round()
            && game.players[self.seat]
                .stats
                .get("perfectStreak")
                .and_then(Value::as_f64)
                == Some(0.)
        {
            self.unknown.remove("/self/perfectStreak");
        }
        if game.rng.meta.0 != MatchRng::new(1).meta.0 {
            let expected = decision::after_action(&game, self.seat)?;
            let uncertain_layers = projection::open_layers(&base, &game, &alts, self.seat);
            for alt in alts {
                projection::varied(
                    &expected,
                    &decision::after_action(&alt, self.seat)?,
                    "",
                    &mut self.unread,
                );
            }
            defer_layers(
                &mut game.players[self.seat],
                &base.players[self.seat],
                &mut self.unknown,
                uncertain_layers,
            );
        }
        self.player = game.players[self.seat].clone();
        self.uid = game.state.uid_seq;
        self.last = game.state.last_results;
        self.settled = true;
        Ok(())
    }
}

/// Preserve known details when the view shows only the mark.
fn recognize_marks(seen: Vec<Value>, mut known: Vec<Value>) -> Vec<Value> {
    seen.into_iter()
        .map(|mark| {
            let same = |old: &Value| {
                let mut facts = mark.as_object().into_iter().flatten();
                facts.all(|(k, v)| matches!(k.as_str(), "round" | "healSeat") || old[k] == *v)
            };
            match known.iter().position(same) {
                Some(i) => known.remove(i),
                None => mark,
            }
        })
        .collect()
}

pub fn read_view(
    season: &Season,
    prior: Option<&Book>,
    game_id: &str,
    mode: &str,
    seats: usize,
    seat: usize,
    mut view: Value,
    account: Option<Value>,
) -> Result<(Book, Reading, Value), String> {
    let round: i32 = field(&view, "round")?;
    let prior = prior
        .filter(|b| b.game_id == game_id && b.mode == mode && b.seats == seats && b.seat == seat);
    // After the first choice, advance the history only through reported battles.
    if let Some(b) = prior.filter(|b| b.player.ready || !b.cold)
        && !(b.round == 0 && round == 1)
        && round != b.round + i32::from(b.settled)
    {
        return Err("missing battle or out-of-order round".into());
    }
    let prior = prior.filter(|b| b.round == round || b.settled || (b.round == 0 && round == 1));
    if prior.is_some_and(|b| b.player.ready && !b.settled) {
        return Err("report the battle first".into());
    }
    let boss_seen = !view["boss"].is_null();
    let mut context = prior.map_or_else(|| json!({}), |b| b.context.clone());
    for k in ["round", "map", "boss", "factions", "disabledBonds"] {
        if !view[k].is_null() {
            context[k] = view[k].clone()
        } else if !context[k].is_null() {
            view[k] = context[k].clone()
        }
    }
    if let Some(extra) = field::<Option<Vec<String>>>(&view, "addonsDisabled")? {
        let mut ids = field::<Option<Vec<String>>>(&context, "disabledBonds")?.unwrap_or_default();
        ids.extend(extra);
        ids.sort();
        ids.dedup();
        context["disabledBonds"] = json!(ids);
        view["disabledBonds"] = context["disabledBonds"].clone();
    }
    if season.modes.get(mode)?.hidden_round() == Some(round)
        && prior.is_some_and(|b| b.round != round)
        && !boss_seen
    {
        context["boss"] = Value::Null;
        view["boss"] = Value::Null;
    }
    let mut account = account
        .or_else(|| prior.map(|b| b.account.clone()))
        .unwrap_or_else(|| json!({}));
    if view["choice"]["kind"] == "diy" && account.is_object() {
        account["diy"] = choice::diy_slots(&view["choice"])?;
    }
    let mut game = observed_game(season, mode, seats, seat, &view, Some(account.clone()))?;
    let mut unknown = prior.map(|b| b.unknown.clone()).unwrap_or_default();
    if prior.is_none() && round > 0 {
        unknown.extend(
            [
                "/lastBattle",
                "/self/pendingFunds",
                "/self/roundGained",
                "/self/itemIncome",
                "/self/perfectStreak",
                "/activeTactics",
                "/activeBounties",
                "/commandMarks",
            ]
            .map(String::from),
        );
    }
    let start = prior.is_some_and(|b| b.round != round);
    let leader = game.gd.is_leader_round(round);
    // Until a page of a leader's rest shows it, the common life is the sum of lives that this seat may not know.
    if leader
        && prior.is_none_or(|b| b.team_lp.is_none())
        && (seats > 1 || prior.is_none() || unknown.contains("/self/lp"))
    {
        unknown.insert("/teamLp".into());
    }
    let cold = !start && prior.map_or(round > 0, |b| b.cold);
    let mut unread = prior.map(|b| b.unread.clone()).unwrap_or_default();
    let prep = matches!(
        view["choice"]["kind"].as_str(),
        None | Some("command" | "personal")
    );
    let overlay = view["self"].is_null()
        && matches!(
            view["choice"]["kind"].as_str(),
            Some("personal" | "command")
        );
    if overlay && prior.is_none() {
        return Err("a covered inventory requires a prior ledger".into());
    }
    let entering = prep && prior.is_some_and(|b| !b.prepared || start);
    let mut corrections = Vec::new();
    if let Some(b) = prior {
        let marks = std::mem::take(&mut game.players[seat].command_marks);
        b.install(&mut game);
        if !view["commandMarks"].is_null() {
            let known = std::mem::take(&mut game.players[seat].command_marks);
            game.players[seat].command_marks = recognize_marks(marks, known);
        }
        if start || entering {
            if start {
                if unknown.remove("/self/pendingFunds") {
                    unknown.insert("/self/funds".into());
                }
                if unread.remove("/self/pendingFunds") {
                    unread.insert("/self/funds".into());
                }
                unknown.remove("/self/roundGained");
                // All expiring overflow has been resolved at prep end.
                unknown.remove("/self/overflowWarning");
                // Shop roll happens before the intervening choice page.
                unread.insert("/self/shop/slots".into());
            }
            if entering && let Some(field) = view["self"]["deployField"].as_str() {
                game.players[seat].set_observed_field(field)?;
            }
            let base = game.clone();
            let open = projection::rest_context(unknown.union(&unread).cloned().collect());
            let advance = |mut g: Match| {
                if start {
                    g.state.phase = Phase::RoundStart;
                    g.start_round_seats(&[seat]);
                }
                if entering {
                    g.state.phase = Phase::Prep;
                    g.start_preparation(seat);
                }
                Ok(g)
            };
            let mut alts = projection::rolls(&base, seat, advance)?;
            game = alts.remove(0);
            // A teammate’s gift can enter the overflow queue when the hand is full.
            if start
                && round > 1
                && seats > 1
                && base.players[seat].hand.iter().all(Option::is_some)
            {
                unknown.insert("/self/roundGained".into());
                unknown.insert("/self/overflowWarning".into());
                projection::unread_gain_layers(&game, &mut unknown);
            }
            let expected = decision::after_action(&game, seat)?;
            let mut rolls = vec![expected.clone()];
            let uncertain_layers = projection::open_layers(&base, &game, &alts, seat);
            let mut hidden_varies = false;
            for alt in alts {
                hidden_varies |= projection::hidden(&game.players[seat]) != projection::hidden(&alt.players[seat]);
                let other = decision::after_action(&alt, seat)?;
                projection::varied(&expected, &other, "", &mut unread);
                rolls.push(other);
            }
            let drawn = game.rng.meta.0 != MatchRng::new(1).meta.0;
            let before = decision::after_action(&base, seat)?;
            if entering && !overlay && drawn {
                let arrivals = gear::arrivals(&base, &before, &view);
                let sample = |seed| projection::roll_toward(base.clone(), seed, &arrivals, advance).map(Some);
                let found = projection::match_rest(seat, hidden_varies, sample, &view, open, &mut rolls)?;
                if let Some((roll, _, ambiguous)) = found {
                    game = roll;
                    keep_known(&mut game.players[seat], &base.players[seat], &ambiguous)?;
                    unknown.extend(ambiguous);
                }
            }
            defer_layers(
                &mut game.players[seat],
                &base.players[seat],
                &mut unknown,
                uncertain_layers,
            );
            if entering && !overlay {
                if expected["self"]["command"]["targetType"] == "SHOP_SLOT"
                    || game.command_needs_ally_health(seat)
                {
                    unread.insert("/self/command/usable".into());
                }
                let ignore = unknown.union(&unread).cloned().collect();
                corrections.extend(gear::reconcile(&base, &before, &expected, &rolls, &view, &ignore));
                unread.clear();
            }
        }
    }
    let mut known = None;
    if prep && !overlay {
        if !view["self"].is_object() {
            return Err("missing or invalid self".into());
        }
        let ps = &mut game.players[seat];
        if prior.is_some() {
            let names = crate::pieces::recognize(ps, &view["self"]);
            ps.renumber(&names);
            let last = names.values().copied().max().unwrap_or(0);
            game.state.uid_seq = game.state.uid_seq.max(last);
            known = Some(ps.clone());
        }
        ps.alive = true;
        ps.eliminated_round = None;
        if view["choice"].is_null() {
            // A full inventory with no page over it: the page timed out or was answered.
            ps.personal_choice = Value::Null;
            ps.command_drafts.clear();
        }
        ps.board.clear();
        ps.hand.fill(None);
        let visible = ps.visible_temp().len();
        ps.temp[..visible].fill(None);
        unknown.remove("/self/funds");
        unknown.remove("/self/lp");
        unknown.remove("/teamLp");
        if view["self"]["strategy"].is_null() {
            view["self"]["strategy"] = json!(ps.band_id);
        }
    }
    if !view["commandMarks"].is_null() {
        unknown.remove("/commandMarks");
    }
    if unknown.contains("/activeBounties")
        && view["bountyKeys"].as_array().is_some_and(Vec::is_empty)
        && view["activeBounties"].is_null()
        && game.players[seat].bounties.is_empty()
    {
        unknown.remove("/activeBounties");
    }
    if !view["activeBounties"].is_null() {
        let active = rows(&view, "activeBounties")?;
        let cards = game.gd.choices()["cards"]["bounty"].clone();
        let old = std::mem::take(&mut game.players[seat].bounties);
        for row in active {
            let id = field::<&str>(row, "id")?;
            let left = field::<f64>(row, "roundsLeft")?;
            if left.fract() != 0. {
                return Err("noninteger bounty duration".into());
            }
            if let Some(b) = old
                .iter()
                .find(|b| b["card"]["effectId"] == id && b["roundsLeft"].as_f64() == Some(left))
            {
                game.players[seat].bounties.push(b.clone());
                continue;
            }
            let card = cards
                .as_array()
                .into_iter()
                .flatten()
                .find(|c| c.get("effectId").unwrap_or(&c["id"]) == id)
                .ok_or("unknown bounty")?;
            if !game.add_bounty(seat, card) {
                return Err("invalid bounty enemy".into());
            }
            let b = game.players[seat].bounties.last_mut().unwrap();
            if left < 1. || left > b["roundsLeft"].as_f64().unwrap_or_default() {
                return Err("invalid remaining bounty rounds".into());
            }
            b["roundsLeft"] = row["roundsLeft"].clone();
        }
        unknown.remove("/activeBounties");
    }
    unknown.remove("/self/command/usable");
    let kind = choice::read(&mut game, seat, &view["choice"])?;
    if start && kind == DecisionKind::Card && seats > 1 {
        // choice::read validated indices and restored the season's team flag.
        // Apply each public pick once across repeated reads and snapshot restores.
        for i in field::<Vec<usize>>(&view["choice"], "taken")? {
            let card = game.state.sp["cards"][i].clone();
            game.receive_team_card(seat, &card);
        }
    }
    if kind == DecisionKind::Card {
        let mut seen = json!({});
        for key in ["lp", "funds"] {
            if !view["self"][key].is_null() {
                seen[key] = json!(seat::amount(&view["self"], key)?);
            }
        }
        let ps = &mut game.players[seat];
        if prior.is_some() && !cold {
            let expected = json!({"self":{"lp":ps.lp,"funds":ps.funds}});
            let ignore = unknown.union(&unread).cloned().collect();
            corrections.extend(projection::compare(&expected, &json!({"self":seen}), &ignore));
        }
        for (key, value) in [("lp", &mut ps.lp), ("funds", &mut ps.funds)] {
            if let Some(n) = seen[key].as_f64() {
                *value = n;
                let path = format!("/self/{key}");
                unknown.remove(&path);
                unread.remove(&path);
            }
        }
    }
    let allies = visible_allies(&view["allies"], seat, seats)?;
    // Every seat of a team brings its enemies to the counter of a leader battle.
    let team = seats > 1 && (Some(round) == game.gd.hidden_round() || round == game.gd.boss_round());
    let mut seats_known = !team;
    if kind == DecisionKind::Prep && !overlay {
        let complete = install_ally_health(&mut game, seat, &allies);
        seats_known |= complete;
        let life = if leader { seat::amount(&view, "teamLp")? } else { seat::amount(&view["self"], "lp")? };
        seat::read(&mut game, seat, &view["self"], known.as_ref(), life)?;
        let first = cold && prior.is_none_or(|b| !b.prepared);
        game.settle_observed_layer_rewards(seat, first);
        if game.players[seat].command.is_null() {
            game.sync_command(seat);
        }
        game.restore_observed_unit_marks(seat);
        for bond in view["self"]["bonds"].as_array().into_iter().flatten() {
            if bond["layers"].is_number()
                && let Some(id) = bond["bondId"].as_str()
            {
                unknown.remove(&format!("/self/bonds/{id}"));
            }
        }
        if !complete && game.command_needs_ally_health(seat) {
            unknown.insert("/self/command/usable".into());
        }
    }
    let mut unread_command = false;
    if kind == DecisionKind::Prep && !overlay {
        const USES: &str = "/self/command/usesLeft";
        const COOLDOWN: &str = "/self/command/cooldown";
        let command = game.command_view(seat);
        let shown = &view["self"]["command"];
        if cold && prior.is_none_or(|b| !b.prepared) {
            if command["usesLeft"].is_number() {
                unknown.insert(USES.into());
            }
            if command["availType"] == "COOLDOWN" {
                unknown.insert(COOLDOWN.into());
            }
        }
        // A lit button has a use left and no cooldown.
        let lit = shown["lit"] == true;
        if shown["usesLeft"].is_number()
            || lit && command["usesLeft"] == 1.
            || start && command["availType"] == "ROUND_RESET"
        {
            unknown.remove(USES);
        }
        if lit || shown["cooldown"].is_number() {
            unknown.remove(COOLDOWN);
        }
        unread_command = !lit
            && command["usable"] == true
            && (unknown.contains(USES) || unknown.contains(COOLDOWN));
    }
    let covered = kind == DecisionKind::Card || overlay;
    if covered {
        let ps = &mut game.players[seat];
        ps.bonds = simcore_match::bonds_meta::compute_bonds(&game.gd, ps);
    }
    let mut frame = decision::view(&game, seat, kind)?;
    if unread_command {
        unknown.insert("/self/command/usable".into());
        frame["observation"]["self"]["command"]["targets"] = json!([]);
        frame["legal"].as_array_mut().unwrap().retain(|a| a[0] != "useCommand");
    }
    if leader {
        frame["observation"]["self"]["lp"] = Value::Null;
    }
    project_visible(&mut frame, &view, allies, kind, !cold)?;
    if view["self"]["overflowWarning"].is_boolean() && unknown.remove("/self/overflowWarning") {
        frame["observation"]["self"]["overflowWarning"] = view["self"]["overflowWarning"].clone();
    }
    let mut masked = unknown.clone();
    if !prep || overlay {
        masked.extend(unread.iter().filter(|p| !p.starts_with("/choice")).cloned());
    } else {
        unread.clear();
    }
    if covered && !masked.contains("/self/board") {
        // Read membership from the board. Keep the last known layer count until a rest page resolves it.
        masked.remove("/self/bonds");
    }
    for path in &masked {
        if covered && path.starts_with("/self/bonds/") {
            continue;
        }
        projection::mask(&mut frame["observation"], path);
    }
    frame["unknown"] = json!(masked);
    if let Some(keys) = field::<Option<Vec<String>>>(&view, "enemyKinds")? {
        if !view["nextEnemies"].is_null() {
            return Err("supply either enemyKinds or nextEnemies".into());
        }
        if kind == DecisionKind::Prep {
            let preview = game.observed_preview(seat, view["boss"].as_str(), &keys);
            project_preview(&mut frame["observation"], preview);
        }
    }
    if let Some(mut rows) = field::<Option<Vec<Vec<String>>>>(&view, "bountyKeys")?
        && !unknown.contains("/activeBounties")
    {
        let targets = game.players[seat]
            .bounties
            .iter()
            .filter_map(|b| b["card"]["enemyKey"].as_str())
            .collect::<std::collections::BTreeSet<_>>();
        if let Some(icons) = view["enemyKinds"].as_array() {
            for b in &game.players[seat].bounties {
                if b["card"]["coin"].as_f64() == Some(0.)
                    && let Some(id) = b["card"]["enemyKey"].as_str()
                    && icons.iter().any(|k| k == id)
                    && !rows.iter().flatten().any(|k| k == id)
                {
                    rows.push(vec![id.to_owned()]);
                }
            }
        }
        let matches = rows
            .iter()
            .map(|keys| {
                keys.iter()
                    .map(String::as_str)
                    .filter(|k| targets.contains(k))
                    .collect::<std::collections::BTreeSet<_>>()
            })
            .collect::<Vec<_>>();
        if matches.len() != targets.len()
            || matches.iter().any(|s| s.len() != 1)
            || matches
                .iter()
                .flatten()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                != targets
        {
            corrections.push(projection::conflict(
                "/bountyKeys",
                &json!(targets),
                &view["bountyKeys"],
            ));
        }
    }
    frame["corrections"] = json!(corrections);
    let mut gaps = std::collections::BTreeSet::new();
    for piece in frame["observation"]["self"]["board"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["kind"] == "chess")
    {
        let id = piece["charId"].as_str().unwrap_or_default();
        let ops = &account["ops"][id];
        if ops.get("potential").is_none() || ops.get("cultivate").is_none() {
            gaps.insert(id.to_owned());
        }
    }
    frame["accountGaps"] = json!(gaps);
    let mut book = Book::capture(game_id, seat, &game, account, context, unknown, prep, cold);
    if let Some(wave) = frame["observation"]["nextEnemies"].as_array()
        && !wave.is_empty()
        && !book.unknown.contains("/activeBounties")
        && seats_known
    {
        let field = wave.iter().filter(|e| e["source"] != "bounty");
        let field: f64 = field.filter_map(|e| e["count"].as_f64()).sum();
        let bounties = book.player.bounties.iter();
        let bounties: f64 = bounties.filter_map(|b| b["card"]["count"].as_f64()).sum();
        book.enemy_total = Some(game.enemy_counter(field) + bounties);
        book.team_battle = team;
    }
    book.unread = unread;
    if kind == DecisionKind::Prep {
        book.visible = frame["observation"].clone();
        for k in ["moves", "deployMap"] {
            book.visible["self"].as_object_mut().unwrap().remove(k);
        }
    }
    let reading = Reading {
        game_id: game_id.into(),
        seat,
        game,
        kind,
        frame: frame.clone(),
        bonds_unread: book.unread.contains("/self/bonds"),
    };
    Ok((book, reading, frame))
}
