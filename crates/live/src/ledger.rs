//! The state kept between requests: one player's rule data and what is still unknown about it.
use super::*;
use serde::Serialize;
use simcore_match::{match_state::Phase, player_state::PlayerState};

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
    pub visible: Value,
    // Paths a random roll changed and no view has shown yet: a draft, a battle or a page covers them.
    pub unread: std::collections::BTreeSet<String>,
    pub player: PlayerState,
    uid: u64,
    last: Vec<(String, Value)>,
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

impl Book {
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
            visible: Value::Null,
            unread: Default::default(),
            account,
            context,
            player: game.players[seat].clone(),
            uid: game.state.uid_seq,
            last: game.state.last_results.clone(),
        }
    }
    fn install(&self, game: &mut Match) {
        let mut ps = self.player.clone();
        ps.diy_records = game.players[self.seat].diy_records.clone();
        game.players[self.seat] = ps;
        game.state.uid_seq = self.uid;
        game.state.last_results = self.last.clone();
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
        if missing || !result["layerGains"].is_object() {
            // Battles add layers to active bonds only. One without a member in the next view stays unknown until
            // its layers are shown again.
            let raised = self.player.bonds.iter().filter(|(_, bond)| bond.active);
            self.unknown.extend(
                raised
                    .filter(|(id, _)| !game.gd.no_stack(id))
                    .map(|(id, _)| format!("/self/bonds/{id}")),
            );
        }
        if missing {
            if result.get("leaked").is_some() {
                return Err("supply leaks or leaked".into());
            }
            self.unknown.extend(
                [
                    "/lastBattle",
                    "/self/perfectStreak",
                    "/self/pendingFunds",
                    "/self/lp",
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
        // A leader battle charges the shared life pool by the field's result, which one seat's report does not
        // carry. Its life points are read from the next view.
        if game.needs_team_lp_readback()
            || round == game.gd.boss_round()
            || Some(round) == game.gd.hidden_round()
        {
            self.unknown.insert("/self/lp".into());
        }
        self.unknown.remove("/lastBattle");
        // Ducks and, in a team, a leaked bounty that teammates bring down also pay this seat. Neither shows in its
        // own bounties.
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
        let base = game.clone();
        game.settle_observed(self.seat, result.clone(), victory)?;
        // A broken streak is certain. A battle without leaks can still be imperfect.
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
        if game.rng.meta.0 != base.rng.meta.0 {
            let expected = decision::after_action(&game, self.seat)?;
            for seed in 2..=8 {
                let mut alt = base.clone();
                alt.rng = simcore_match::match_state::MatchRng::new(seed);
                alt.settle_observed(self.seat, result.clone(), victory)?;
                projection::varied(
                    &expected,
                    &decision::after_action(&alt, self.seat)?,
                    "",
                    &mut self.unread,
                );
            }
        }
        self.player = game.players[self.seat].clone();
        self.uid = game.state.uid_seq;
        self.last = game.state.last_results;
        self.settled = true;
        Ok(())
    }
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
    // A match joined midway may show unrelated rounds. One followed from the first choice moves on to the next
    // round only by a reported battle.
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
    // One unknown counter does not make this a match joined midway.
    let cold = !start && prior.map_or(round > 0, |b| b.cold);
    let mut unread = prior.map(|b| b.unread.clone()).unwrap_or_default();
    let prep = matches!(
        view["choice"]["kind"].as_str(),
        None | Some("command" | "personal")
    );
    // A page may cover the inventory, which then stays as it was.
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
            game.players[seat].command_marks = marks;
        }
        if start || entering {
            if start {
                if unknown.remove("/self/pendingFunds") {
                    unknown.insert("/self/funds".into());
                }
                unknown.remove("/self/roundGained");
                // All expiring overflow has been resolved at prep end.
                unknown.remove("/self/overflowWarning");
                // Shop roll happens before the intervening choice page.
                unread.insert("/self/shop/slots".into());
            }
            // The hidden leader draws new pairs, and the round start already checks where pieces may stand.
            if entering && let Some(field) = view["self"]["deployField"].as_str() {
                game.players[seat].set_observed_field(field)?;
            }
            let base = game.clone();
            let advance = |g: &mut Match| {
                if start {
                    g.state.phase = Phase::RoundStart;
                    g.start_round_seats(&[seat]);
                }
                if entering {
                    g.state.phase = Phase::Prep;
                    g.start_preparation(seat);
                }
            };
            advance(&mut game);
            // A teammate may send an operator at the round start. With a full hand it waits out of sight.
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
            // A rolled equipment can merge with a worn copy.
            let samples = if game.rng.meta.0 != base.rng.meta.0 {
                48
            } else {
                4
            };
            let mut uncertain_layers = Default::default();
            for seed in 2..=samples {
                let mut alt = base.clone();
                alt.rng = simcore_match::match_state::MatchRng::new(seed);
                advance(&mut alt);
                projection::varied_layers(&game, &alt, seat, &mut uncertain_layers);
                projection::varied(
                    &expected,
                    &decision::after_action(&alt, seat)?,
                    "",
                    &mut unread,
                );
            }
            if unread.contains("/self/bonds") {
                game.players[seat].layers = base.players[seat].layers.clone();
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
                corrections.extend(projection::compare(&expected, &view, &ignore));
                unread.clear();
            }
        }
    }
    if prep && !overlay {
        let ps = &mut game.players[seat];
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
        if view["self"]["strategy"].is_null() {
            view["self"]["strategy"] = json!(ps.band_id);
        }
    }
    if !view["commandMarks"].is_null() {
        unknown.remove("/commandMarks");
    }
    // An empty bounty list settles an unknown one. Names alone do not tell the pay, the number or the rounds left.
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
        // Apply the picks of the seats before this one once, on the first view of the page.
        for i in field::<Vec<usize>>(&view["choice"], "taken")? {
            let card = game.state.sp["cards"][i].clone();
            game.receive_team_card(seat, &card);
        }
    }
    let allies = visible_allies(&view["allies"], seat, seats)?;
    if kind == DecisionKind::Prep && !overlay {
        let complete = install_ally_health(&mut game, seat, &allies);
        seat::read(&mut game, seat, &view["self"], prior.map(|b| &b.player))?;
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
    let mut frame = decision::view(&game, seat, kind)?;
    project_visible(&mut frame, &view, allies, kind, !cold)?;
    if view["self"]["overflowWarning"].is_boolean() && unknown.remove("/self/overflowWarning") {
        frame["observation"]["self"]["overflowWarning"] = view["self"]["overflowWarning"].clone();
    }
    // One sample of an open random roll is not an observation. `unread` stays until the next full inventory.
    let mut masked = unknown.clone();
    if !prep || overlay {
        masked.extend(unread.iter().filter(|p| !p.starts_with("/choice")).cloned());
    } else {
        unread.clear();
    }
    for path in &masked {
        projection::mask(&mut frame["observation"], path);
    }
    frame["unknown"] = json!(masked);
    if let Some(keys) = field::<Option<Vec<String>>>(&view, "enemyKinds")? {
        if !view["nextEnemies"].is_null() {
            return Err("supply either enemyKinds or nextEnemies".into());
        }
        if kind == DecisionKind::Prep {
            // Whether a partner shares this leader field. Only the right side implies one.
            let mut paired = field::<Option<bool>>(&view, "paired")?;
            if seats == 1 {
                if paired == Some(true) {
                    return Err("a solo seat has no partner".into());
                }
                paired = Some(false);
            } else if view["self"]["deployField"] == "bossR" {
                if paired == Some(false) {
                    return Err("the right side requires a pair".into());
                }
                paired = Some(true);
            }
            let preview = game.observed_preview(seat, view["boss"].as_str(), &keys, paired);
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
        // A training target may be listed among the ordinary enemies instead (see Match::observed_preview).
        if let Some(kinds) = view["enemyKinds"].as_array() {
            for b in &game.players[seat].bounties {
                if b["card"]["coin"].as_f64() == Some(0.)
                    && let Some(id) = b["card"]["enemyKey"].as_str()
                    && kinds.iter().any(|k| k == id)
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
    {
        book.enemy_total = Some(
            wave.iter()
                .filter(|e| e["source"] != "bounty")
                .filter_map(|e| e["count"].as_f64())
                .sum::<f64>()
                + book
                    .player
                    .bounties
                    .iter()
                    .filter_map(|b| b["card"]["count"].as_f64())
                    .sum::<f64>(),
        );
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
    };
    Ok((book, reading, frame))
}
