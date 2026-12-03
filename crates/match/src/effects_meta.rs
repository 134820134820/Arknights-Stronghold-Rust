use crate::{
    array,
    flow::infra::EffectEvent,
    gamedata::item_key,
    int, map_piece,
    match_state::Match,
    operator_traits::dispatch_operator_traits,
    player::{economy::bump, pieces::Area},
    player_state::{Piece, PieceKind},
    truthy,
};
use serde_json::{Value, json};

pub const MAX_DEPTH: usize = 6;

#[derive(Clone, Default)]
pub(crate) struct EffectDispatch {
    depth: usize,
    preview: bool,
    pub(crate) prep_end: Vec<usize>,
    refresh: Vec<(usize, Vec<u64>)>,
}

#[derive(Clone, Copy)]
pub enum EffectSource<'a> {
    Global(&'a str),
    Choice(&'a Value),
    Band(&'a str),
    Bond(&'a str),
    Garrison {
        record: &'a Value,
        piece: &'a Piece,
        area: &'a str,
        copied_from: Option<&'a Piece>,
    },
    Item {
        piece: &'a Piece,
        holder: Option<&'a Piece>,
    },
    Persistent(&'a Value),
}

/// A handler registered for a native meta key. Failed handler calls are recorded and dispatch continues.
pub type HandlerFn =
    fn(&mut Match, usize, &str, EffectSource<'_>, &mut Value) -> Result<(), String>;

#[derive(Clone, Copy)]
pub struct MetaHandler {
    pub hooks: &'static [&'static str],
    pub call: HandlerFn,
    pub run: bool,
    pub garrison_hooks: Option<fn(&Value) -> &'static [&'static str]>,
    pub after_elimination: bool,
}

#[derive(Clone, Default)]
pub struct MetaRegistry {
    handlers: Vec<(String, MetaHandler)>,
}

impl MetaRegistry {
    pub fn register(&mut self, key: &str, handler: MetaHandler) -> Result<(), String> {
        let valid = key.split_once(':').is_some_and(|(kind, id)| {
            matches!(
                kind,
                "garrison" | "band" | "bond" | "item" | "choice" | "effect" | "global"
            ) && !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.:#".contains(&b))
        });
        if !valid {
            return Err(format!("invalid meta key {key}"));
        }
        if let Some((_, existing)) = self.handlers.iter_mut().find(|(k, _)| k == key) {
            *existing = handler;
        } else {
            self.handlers.push((key.into(), handler));
        }
        Ok(())
    }

    pub fn unregister(&mut self, key: &str) -> bool {
        let Some(i) = self.handlers.iter().position(|(k, _)| k == key) else {
            return false;
        };
        self.handlers.remove(i);
        true
    }

    pub fn get(&self, key: &str) -> Option<MetaHandler> {
        self.handlers
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, h)| *h)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.handlers.iter().map(|(k, _)| k.as_str())
    }
}

pub fn garrison_hook(event: &str) -> Option<&'static str> {
    Some(match event {
        "SERVER_GAIN" => "onGain",
        "SERVER_PREP_START" => "onPrepStart",
        "SERVER_PREP_FIN" => "onPrepEnd",
        "SERVER_CHESS_SOLD" => "onSold",
        "SERVER_PRICE" => "onPrice",
        "SERVER_REFRESH_SHOP" => "onRefresh",
        "SERVER_BATTLE_FIN" => "onBattleResult",
        _ => return None,
    })
}

impl Match {
    fn call_meta(
        &mut self,
        seat: usize,
        key: &str,
        handler: MetaHandler,
        hook: &str,
        source: EffectSource<'_>,
        ev: &mut Value,
        allow_run: bool,
    ) -> bool {
        if !handler.hooks.contains(&hook) && !(allow_run && handler.run) {
            return false;
        }
        if let Err(error) = (handler.call)(self, seat, hook, source, ev)
            && !self.effect_dispatch.preview
        {
            self.state.report_error(&format!("{key}.{hook}"), &error);
        }
        true
    }

    pub fn run_effect_key(
        &mut self,
        seat: usize,
        key: &str,
        hook: &str,
        source: EffectSource<'_>,
        ev: &mut Value,
    ) -> bool {
        let Some(h) = self.meta_registry.get(key) else {
            return false;
        };
        if !h.hooks.contains(&hook) && !h.run {
            return false;
        }
        if self.effect_dispatch.depth >= MAX_DEPTH {
            return true;
        }
        self.effect_dispatch.depth += 1;
        let ran = self.call_meta(seat, key, h, hook, source, ev, true);
        self.effect_dispatch.depth -= 1;
        ran
    }

    fn call_registered(
        &mut self,
        seat: usize,
        key: &str,
        hook: &str,
        source: EffectSource<'_>,
        ev: &mut Value,
    ) -> bool {
        if let Some(h) = self.meta_registry.get(key) {
            self.call_meta(
                seat,
                key,
                h,
                hook,
                source,
                ev,
                matches!(source, EffectSource::Garrison { .. }),
            )
        } else {
            crate::builtin_meta::run(self, seat, hook, source, ev)
        }
    }

    pub fn dispatch_preview(
        &self,
        seat: usize,
        player: crate::player_state::PlayerState,
        hook: &'static str,
        ev: Value,
    ) -> Result<Value, String> {
        Ok(self
            .isolated_preview(seat, player)?
            .emit_effect(seat, hook, ev))
    }

    pub(crate) fn isolated_preview(
        &self,
        seat: usize,
        player: crate::player_state::PlayerState,
    ) -> Result<Self, String> {
        if self
            .players
            .get(seat)
            .is_none_or(|p| p.player_id != player.player_id)
        {
            return Err("invalid preview seat".into());
        }
        let mut isolated = self.clone();
        isolated.players[seat] = player;
        isolated.effect_dispatch.preview = true;
        Ok(isolated)
    }

    pub(crate) fn emit_effect(&mut self, seat: usize, hook: &'static str, ev: Value) -> Value {
        self.dispatch_effect(seat, hook, None, None, ev, None)
    }

    pub(crate) fn holding_event(
        &mut self,
        seat: usize,
        hook: &'static str,
        piece: Piece,
        ev: Value,
    ) {
        self.dispatch_effect(seat, hook, Some(piece), None, ev, None);
    }

    pub(crate) fn run_queued_effects(&mut self, start: usize) {
        let events: Vec<_> = self.effect_events.drain(start..).collect();
        for event in events {
            self.dispatch(event);
        }
    }

    pub(crate) fn note_consumed_chess(&mut self, seat: usize, uids: &[u64]) {
        for (target, consumed) in &mut self.effect_dispatch.refresh {
            if *target == seat {
                consumed.extend_from_slice(uids);
            }
        }
    }

    pub(crate) fn dispatch_effect(
        &mut self,
        seat: usize,
        hook: &'static str,
        piece: Option<Piece>,
        holder_uid: Option<u64>,
        mut ev: Value,
        skip_key: Option<&str>,
    ) -> Value {
        let Some(ps) = self.players.get(seat) else {
            return ev;
        };
        if truthy(&ev["preview"]) && !self.effect_dispatch.preview {
            return self
                .dispatch_preview(seat, ps.clone(), hook, ev.clone())
                .unwrap_or(ev);
        }
        if !ps.alive || self.effect_dispatch.depth >= MAX_DEPTH {
            return ev;
        }
        self.effect_events.push(EffectEvent {
            player_id: ps.player_id.clone(),
            hook,
            piece: piece.clone(),
            holder_uid,
            data: ev.clone(),
        });
        let depth = self.effect_dispatch.depth;
        self.effect_dispatch.depth += 1;
        if let Some(piece) = &piece {
            ev["piece"] = json!(piece);
        }
        let defer = hook == "onPrepEnd";
        if defer {
            self.effect_dispatch.prep_end.push(seat);
            bump(&mut self.players[seat].deferred, "_deferItemMerge", 1.);
        }
        let refresh = (hook == "onRefresh").then(|| self.refresh_pieces(seat));
        if refresh.is_some() {
            self.effect_dispatch.refresh.push((seat, Vec::new()));
        }
        if hook == "onPrice" {
            self.garrisons(seat, hook, None, &mut ev, None);
        }
        crate::builtin_meta::globals(self, seat, hook, &mut ev);
        let globals: Vec<_> = self
            .meta_registry
            .handlers
            .iter()
            .filter(|(k, _)| k.starts_with("global:"))
            .cloned()
            .collect();
        for (key, h) in globals {
            self.call_meta(
                seat,
                &key,
                h,
                hook,
                EffectSource::Global(&key),
                &mut ev,
                false,
            );
        }
        if let Some(id) = self.players[seat].band_id.clone() {
            let key = format!("band:{id}");
            let fallback = self
                .gd
                .band(&id)
                .and_then(|b| b["effectRef"].as_str())
                .map(|b| format!("band:{b}"));
            if crate::band_commands::command_skill(&self.gd, &self.players[seat]).is_some() {
                crate::builtin_meta::run(self, seat, hook, EffectSource::Band(&id), &mut ev);
                self.command_passive(seat, hook, &mut ev);
            } else if let Some(h) = self
                .meta_registry
                .get(&key)
                .or_else(|| fallback.as_deref().and_then(|k| self.meta_registry.get(k)))
            {
                self.call_meta(seat, &key, h, hook, EffectSource::Band(&id), &mut ev, false);
            } else {
                crate::builtin_meta::run(self, seat, hook, EffectSource::Band(&id), &mut ev);
            }
        }
        let gd = self.gd.clone();
        // visiShip owns the only built-in bond price hook. Registered overrides retain full dispatch.
        if hook == "onPrice" && self.meta_registry.handlers.is_empty() {
            if gd.bond_ids.iter().any(|id| id == "visiShip") {
                crate::builtin_meta::run(self, seat, hook, EffectSource::Bond("visiShip"), &mut ev);
            }
            // Built-in traits, equipped items and persistent effects have no onPrice hook.
            self.effect_dispatch.depth = depth;
            return ev;
        } else {
            for id in &gd.bond_ids {
                self.call_registered(
                    seat,
                    &format!("bond:{id}"),
                    hook,
                    EffectSource::Bond(id),
                    &mut ev,
                );
            }
        }
        let mut traits = Vec::new();
        let result = dispatch_operator_traits(
            &gd,
            &self.players[seat],
            hook,
            piece.as_ref(),
            |key, _, p, handler| {
                if let Some(handler) = handler {
                    traits.push((key.to_owned(), p.clone(), handler));
                }
            },
        );
        if let Err(e) = result {
            self.state.report_error(hook, &format!("{e:?}"));
        }
        for (key, p, handler) in traits {
            self.run_trait(seat, &key, &p, &handler);
        }
        if hook != "onPrice" {
            self.garrisons(seat, hook, piece.as_ref(), &mut ev, refresh.as_deref());
        }
        if refresh.is_some() {
            self.effect_dispatch.refresh.pop();
        }
        let pairs: Vec<_> = self.players[seat]
            .all_chess()
            .into_iter()
            .flat_map(|p| p.items.iter().flatten().map(|i| (p.uid, i.uid)))
            .collect();
        if !matches!(hook, "onEquip" | "onArt" | "onDestroy") {
            for (holder_uid, item_uid) in pairs {
                let Some(holder) = map_piece(&self.players[seat], holder_uid).cloned() else {
                    continue;
                };
                let Some(item) = holder.items.iter().flatten().find(|i| i.uid == item_uid) else {
                    continue;
                };
                self.call_registered(
                    seat,
                    &self.item_handler_key(&item.id),
                    hook,
                    EffectSource::Item {
                        piece: item,
                        holder: Some(&holder),
                    },
                    &mut ev,
                );
            }
        }
        for r in self.players[seat].effects.clone() {
            let Some(key) = r["key"].as_str() else {
                continue;
            };
            if Some(key) != skip_key {
                self.call_registered(seat, key, hook, EffectSource::Persistent(&r), &mut ev);
            }
        }
        if defer {
            self.effect_dispatch.prep_end.pop();
            bump(&mut self.players[seat].deferred, "_deferItemMerge", -1.);
        }
        self.effect_dispatch.depth = depth;
        ev
    }

    pub fn dispatch_eliminated(&mut self, seat: usize, hook: &'static str, mut ev: Value) -> Value {
        if self.players.get(seat).is_none_or(|p| p.alive) || self.effect_dispatch.depth >= MAX_DEPTH
        {
            return ev;
        }
        self.effect_dispatch.depth += 1;
        for r in self.players[seat].effects.clone() {
            let Some(key) = r["key"].as_str() else {
                continue;
            };
            if self
                .meta_registry
                .get(key)
                .map_or(key == "effect:builtin_gift", |h| h.after_elimination)
            {
                self.call_registered(seat, key, hook, EffectSource::Persistent(&r), &mut ev);
            }
        }
        self.effect_dispatch.depth -= 1;
        ev
    }

    fn refresh_pieces(&self, seat: usize) -> Vec<(Piece, &'static str)> {
        let ps = &self.players[seat];
        let board = ps.board_order().into_iter().map(|(_, p)| (p, "board"));
        let hand = ps.hand.iter().flatten().map(|p| (p, "hand"));
        board
            .chain(hand)
            .filter(|(p, _)| p.kind == PieceKind::Chess)
            .map(|(p, area)| (p.clone(), area))
            .collect()
    }

    fn garrisons(
        &mut self,
        seat: usize,
        hook: &str,
        piece: Option<&Piece>,
        ev: &mut Value,
        refresh: Option<&[(Piece, &str)]>,
    ) {
        match hook {
            "onGain" | "onSold" => {
                if let Some(piece) = piece.filter(|p| p.kind == PieceKind::Chess) {
                    self.run_garrisons(
                        seat,
                        hook,
                        piece,
                        if hook == "onGain" { "gained" } else { "sold" },
                        ev,
                        None,
                    );
                }
            }
            "onPrice" if ev["slot"]["kind"] == "chess" => {
                let piece = Piece {
                    uid: 0,
                    kind: PieceKind::Chess,
                    id: ev["slot"]["id"].as_str().unwrap_or_default().into(),
                    pool_copies: 0,
                    bought_round: 0,
                    meta: Default::default(),
                    items: Some(vec![]),
                    count: None,
                    owner_uid: None,
                    dir: None,
                    extra: Default::default(),
                };
                self.run_garrisons(seat, hook, &piece, "shop", ev, None);
            }
            "onPrepStart" | "onRoundStart" | "onPrepEnd" | "onRefresh" | "onBattleResult" => {
                let owned;
                let list = if let Some(refresh) = refresh {
                    refresh
                } else {
                    owned = self.refresh_pieces(seat);
                    &owned
                };
                for (p, area) in list {
                    if refresh.is_none() {
                        self.run_garrisons(seat, hook, p, area, ev, None);
                        continue;
                    }
                    let ps = &self.players[seat];
                    let current = ps.find(p.uid).and_then(|loc| match loc.area {
                        Area::Board(_) => ps.piece_at(loc).cloned().map(|p| (p, "board")),
                        Area::Hand(_) => ps.piece_at(loc).cloned().map(|p| (p, "hand")),
                        _ => None,
                    });
                    if let Some((p, area)) = current {
                        self.run_garrisons(seat, hook, &p, area, ev, None);
                    } else if self
                        .effect_dispatch
                        .refresh
                        .last()
                        .is_some_and(|(_, ids)| ids.contains(&p.uid))
                    {
                        self.run_garrisons(seat, hook, p, area, ev, None);
                    }
                }
            }
            _ => {}
        }
    }

    fn invest_repeat(&self, seat: usize) -> i32 {
        let Some(b) = self.players[seat]
            .bonds
            .get("investShip")
            .filter(|b| b.active)
        else {
            return 1;
        };
        let rec = self.gd.bond("investShip").unwrap_or(&Value::Null);
        let base = int(&rec["bb"]["count"]).filter(|&n| n > 1).unwrap_or(2);
        let threshold = array(&rec["layerMilestones"])
            .iter()
            .find_map(|r| r["layer"].as_f64().filter(|&n| n > 0.))
            .or_else(|| rec["bb"]["layer"].as_f64().filter(|&n| n > 0.))
            .unwrap_or(100.);
        base + i32::from(b.layers >= threshold)
    }

    fn run_garrisons(
        &mut self,
        seat: usize,
        hook: &str,
        piece: &Piece,
        area: &str,
        ev: &mut Value,
        trigger: Option<&str>,
    ) -> usize {
        self.run_garrisons_as(seat, hook, piece, area, ev, trigger, None)
    }

    fn run_garrisons_as(
        &mut self,
        seat: usize,
        hook: &str,
        piece: &Piece,
        area: &str,
        ev: &mut Value,
        trigger: Option<&str>,
        as_piece: Option<&Piece>,
    ) -> usize {
        let gd = self.gd.clone();
        let ids = self.players[seat]
            .chess(&gd, &piece.id)
            .map(|r| array(&r["garrisonIds"]).to_vec())
            .unwrap_or_default();
        let mut count = 0;
        for g in ids
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|id| gd.garrison(id))
        {
            let event_type = g["eventType"].as_str().unwrap_or_default();
            let key = format!("garrison:{}", g["effectKey"].as_str().unwrap_or_default());
            let runs = self
                .meta_registry
                .get(&key)
                .and_then(|h| h.garrison_hooks)
                .map(|hooks| hooks(g))
                .filter(|v| !v.is_empty())
                .map_or_else(
                    || crate::builtin_meta::garrison_runs(g, hook),
                    |v| v.contains(&hook),
                );
            if let Some(trigger) = trigger {
                if trigger != event_type {
                    continue;
                }
            } else if !runs
                || area == "hand" && g["bbStr"]["conditionkey"] == "character_target_inboard"
            {
                continue;
            }
            let repeat = if hook == "onGain" {
                self.invest_repeat(seat)
            } else {
                1
            };
            let mut ran = false;
            for _ in 0..repeat {
                let owner = as_piece.unwrap_or(piece);
                if trigger == Some("SERVER_GAIN") && !g["operatorTrait"].is_null() {
                    if let Ok(Some(handler)) =
                        crate::operator_traits::operator_trait_handler(&g["operatorTrait"], hook)
                    {
                        self.run_trait(seat, key_of_garrison(g), owner, &handler);
                        ran = true;
                    }
                } else {
                    ran |= self.call_registered(
                        seat,
                        &key,
                        hook,
                        EffectSource::Garrison {
                            record: g,
                            piece: owner,
                            area,
                            copied_from: as_piece.map(|_| piece),
                        },
                        ev,
                    );
                }
            }
            count += usize::from(ran);
        }
        count
    }

    pub fn trigger_garrisons(&mut self, seat: usize, uid: u64, event: &str) -> usize {
        self.trigger_garrisons_as(seat, uid, event, None)
    }

    pub(crate) fn trigger_garrisons_as(
        &mut self,
        seat: usize,
        uid: u64,
        event: &str,
        as_uid: Option<u64>,
    ) -> usize {
        if event == "SERVER_PRICE" || self.effect_dispatch.depth >= MAX_DEPTH {
            return 0;
        }
        let Some(hook) = garrison_hook(event) else {
            return 0;
        };
        let ps = &self.players[seat];
        let Some(loc) = ps.find(uid) else {
            return 0;
        };
        let Some(piece) = ps
            .piece_at(loc)
            .filter(|p| p.kind == PieceKind::Chess)
            .cloned()
        else {
            return 0;
        };
        let as_piece = as_uid
            .and_then(|uid| ps.find(uid))
            .and_then(|loc| ps.piece_at(loc))
            .cloned();
        let area = match as_uid.and_then(|uid| ps.find(uid)).unwrap_or(loc).area {
            Area::Board(_) => "board",
            Area::Hand(_) => "hand",
            Area::Temp(_) => "temp",
        };
        let triggering = as_piece.as_ref().unwrap_or(&piece);
        let mut ev = match hook {
            "onGain" => json!({"piece":triggering,"kind":"chess","source":"trigger"}),
            "onSold" => json!({"piece":triggering,"gain":0}),
            "onRefresh" => json!({"slots":ps.shop.slots,"free":true,"price":0,"trigger":true}),
            _ => json!({"round":self.state.round,"trigger":true}),
        };
        self.effect_dispatch.depth += 1;
        let count = self.run_garrisons_as(
            seat,
            hook,
            &piece,
            area,
            &mut ev,
            Some(event),
            as_piece.as_ref(),
        );
        self.effect_dispatch.depth -= 1;
        count
    }

    pub(crate) fn dispatch_item_effect(
        &mut self,
        seat: usize,
        item: &Piece,
        holder: Option<&Piece>,
        hook: &'static str,
        mut ev: Value,
    ) -> Value {
        if self.effect_dispatch.depth >= MAX_DEPTH {
            return ev;
        }
        self.effect_events.push(EffectEvent {
            player_id: self.players[seat].player_id.clone(),
            hook,
            piece: Some(item.clone()),
            holder_uid: holder.map(|p| p.uid),
            data: ev.clone(),
        });
        self.effect_dispatch.depth += 1;
        self.call_registered(
            seat,
            &self.item_handler_key(&item.id),
            hook,
            EffectSource::Item {
                piece: item,
                holder,
            },
            &mut ev,
        );
        self.effect_dispatch.depth -= 1;
        ev
    }

    pub(crate) fn item_handler_key(&self, id: &str) -> String {
        format!(
            "item:{}",
            item_key(
                self.gd
                    .item(id)
                    .and_then(|r| r["effectRef"].as_str())
                    .unwrap_or(id)
            )
        )
    }
}

pub(crate) fn price_delta(ev: &mut Value, delta: f64) {
    ev["price"] = json!((ev["price"].as_f64().unwrap_or(0.) + delta).max(0.));
}

pub(crate) fn effect_is_live(mark: &Value, round: i32) -> bool {
    truthy(&mark["persistent"]) || mark["round"] == round
}

impl Match {
    pub(crate) fn roll_meta_chess(
        &mut self,
        seat: usize,
        max_tier: i32,
        tier: Option<i32>,
        bond: Option<&str>,
        filter: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<String> {
        self.roll_meta_chess_options(seat, max_tier, tier, bond, filter, false, &[])
    }

    pub(crate) fn roll_meta_chess_options(
        &mut self,
        seat: usize,
        max_tier: i32,
        tier: Option<i32>,
        bond: Option<&str>,
        filter: Option<&dyn Fn(&str) -> bool>,
        ignore_counts: bool,
        exempt: &[&str],
    ) -> Option<String> {
        let ps = &self.players[seat];
        let mut extra = crate::player::acquire::diy_entries(ps, false);
        for &id in exempt {
            if let Some(r) = ps.chess(&self.gd, id)
                && r["recruitTierExempt"] == true
                && truthy(&r["isHidden"])
                && !truthy(&r["isGolden"])
                && !truthy(&r["isDiy"])
                && !self.pool.has(id)
                && !self.chess_excluded(r)
                && !extra.iter().any(|(k, _)| k == id)
            {
                let left = self.gd.pool_copies(id);
                extra.push((
                    id.into(),
                    crate::pool::Entry {
                        tier: self.gd.tier_of(id),
                        cap: left,
                        left,
                        tier_exempt: true,
                    },
                ));
            }
        }
        let matches = |id: &str, _: &crate::pool::Entry| {
            bond.is_none_or(|b| {
                ps.chess(&self.gd, id)
                    .is_some_and(|rec| array(&rec["bonds"]).iter().any(|v| v == b))
            }) && filter.is_none_or(|f| f(id))
        };
        self.pool
            .roll(
                &mut self.rng.meta,
                &crate::pool::RollOptions {
                    max_tier,
                    tier,
                    extra: &extra,
                    filter: Some(&matches),
                    ignore_counts,
                },
            )
            .map(str::to_owned)
    }

    pub(crate) fn grant_chess(
        &mut self,
        seat: usize,
        id: &str,
        source: &str,
        golden: bool,
        require_pool: bool,
    ) -> Option<u64> {
        let ps = &self.players[seat];
        if !ps.alive {
            return None;
        }
        let id = golden
            .then(|| self.gd.golden_id_of(id))
            .flatten()
            .map_or_else(|| id.to_owned(), |g| g.into_owned());
        ps.chess(&self.gd, &id)?;
        let base = self.gd.base_id_of(&id);
        if require_pool
            && (if ps.diy_stock.has(&base) {
                ps.diy_stock.left(&base) < 1
            } else {
                self.pool.has(&base) && self.pool.left(&base) < 1
            })
        {
            return None;
        }
        self.acquire_chess(seat, &id, true, false, source, false)
    }

    pub(crate) fn set_shop_slot(
        &mut self,
        seat: usize,
        i: usize,
        kind: &str,
        id: Option<&str>,
        price: Option<f64>,
        frozen: Option<bool>,
    ) -> bool {
        let ps = &self.players[seat];
        if i >= ps.shop.slots.len() {
            return false;
        }
        let new = if let Some(id) = id {
            if kind == "item" {
                if self.gd.item(id).is_none() {
                    return false;
                }
            } else if !ps
                .chess(&self.gd, id)
                .is_some_and(|r| !self.chess_excluded(r))
            {
                return false;
            }
            let price = price.map(|p| p.trunc().max(0.)).unwrap_or_else(|| {
                if kind == "item" {
                    self.gd.item_price(id)
                } else {
                    self.gd.chess_price(id)
                }
            });
            json!({"kind":kind,"id":id,"basePrice":price,"frozen":frozen.unwrap_or(ps.shop.frozen),"sold":false})
        } else {
            Value::Null
        };
        self.players[seat].shop.slots[i] = new;
        true
    }

    fn run_trait(
        &mut self,
        seat: usize,
        _key: &str,
        _piece: &Piece,
        handler: &crate::dsl_meta::Handler,
    ) {
        let bonds = self.players[seat]
            .bonds
            .iter()
            .map(|(id, b)| (id.clone(), json!(b)))
            .collect();
        handler.dispatch(
            crate::dsl_meta::Hook::RoundStart,
            &mut TraitContext {
                m: self,
                seat,
                bonds,
            },
            None,
        );
    }
}

struct TraitContext<'a> {
    m: &'a mut Match,
    seat: usize,
    bonds: serde_json::Map<String, Value>,
}
impl crate::dsl_meta::PrepContext for TraitContext<'_> {
    fn round(&self) -> i32 {
        self.m.state.round
    }
    fn rng(&mut self) -> Option<&mut simcore_model::rng::Rng> {
        Some(&mut self.m.rng.meta)
    }
    fn bond(&self, id: &str) -> Option<&Value> {
        self.bonds.get(id)
    }
    fn bond_active(&self, id: &str) -> bool {
        self.m.players[self.seat]
            .bonds
            .get(id)
            .is_some_and(|b| b.active)
    }
    fn add_funds(&mut self, amount: f64) {
        self.m.players[self.seat].add_funds(amount);
    }
    fn add_layers(&mut self, bond: &str, amount: f64, reason: &str) {
        self.m.add_layers(self.seat, bond, amount, false, reason);
    }
    fn grant_item(&mut self, id: &str, source: &str) {
        self.m.acquire_item(
            self.seat,
            id,
            crate::player::acquire::ItemGain {
                source,
                ..Default::default()
            },
        );
    }
}

fn key_of_garrison(g: &Value) -> &str {
    g["garrisonId"].as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gamedata::GameData, match_state::MatchOptions, player_state::Seat};
    use std::sync::Arc;

    fn tag(
        _m: &mut Match,
        _seat: usize,
        _hook: &str,
        source: EffectSource<'_>,
        ev: &mut Value,
    ) -> Result<(), String> {
        let value = match source {
            EffectSource::Global(key) => key,
            EffectSource::Persistent(r) => r["key"].as_str().unwrap(),
            _ => unreachable!(),
        };
        ev["calls"].as_array_mut().unwrap().push(json!(value));
        if value == "global:first" {
            Err("test error".into())
        } else {
            Ok(())
        }
    }

    fn nested(
        m: &mut Match,
        seat: usize,
        _hook: &str,
        _source: EffectSource<'_>,
        ev: &mut Value,
    ) -> Result<(), String> {
        let depth = ev["depth"].as_u64().unwrap_or(0);
        let next = m.emit_effect(seat, "onSpend", json!({"depth":depth+1}));
        ev["last"] = next.get("last").unwrap_or(&json!(depth)).clone();
        Ok(())
    }

    #[test]
    fn handlers_share_the_event_in_order_and_bound_nested_dispatch() {
        let gd = Arc::new(GameData::new(Arc::new(json!({})), ""));
        let seat: Seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut m = Match::new(gd, MatchOptions::default(), vec![seat]).unwrap();
        let handler = MetaHandler {
            hooks: &["onPrice"],
            call: tag,
            run: false,
            garrison_hooks: None,
            after_elimination: false,
        };
        for key in [
            "global:first",
            "global:second",
            "global:first",
            "effect:third",
        ] {
            m.meta_registry.register(key, handler).unwrap();
        }
        m.players[0]
            .effects
            .push(json!({"id":"e","key":"effect:third"}));
        let ev = m.emit_effect(0, "onPrice", json!({"calls":[]}));
        assert_eq!(
            ev["calls"],
            json!(["global:first", "global:second", "effect:third"])
        );
        assert_eq!(m.state.error_count, 1);
        let isolated = m
            .dispatch_preview(0, m.players[0].clone(), "onPrice", json!({"calls":[]}))
            .unwrap();
        assert_eq!(isolated["calls"], ev["calls"]);
        assert_eq!(m.state.error_count, 1);

        m.meta_registry
            .register(
                "global:nested",
                MetaHandler {
                    hooks: &["onSpend"],
                    call: nested,
                    ..handler
                },
            )
            .unwrap();
        let ev = m.emit_effect(0, "onSpend", json!({"depth":0}));
        assert_eq!(ev["last"], (MAX_DEPTH - 1) as u64);
        assert_eq!(m.effect_dispatch.depth, 0);
    }
}
