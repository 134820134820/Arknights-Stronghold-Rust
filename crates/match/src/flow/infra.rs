use crate::{
    array,
    board::{self, DeployMap},
    match_state::{Match, MatchEvent, MatchState},
    player_state::{Piece, PlayerState},
    truthy,
};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub struct EffectEvent {
    pub player_id: String,
    pub hook: &'static str,
    pub piece: Option<Piece>,
    pub holder_uid: Option<u64>,
    pub data: Value,
}

impl MatchState {
    pub fn next_uid(&mut self) -> u64 {
        self.uid_seq += 1;
        self.uid_seq
    }

    pub fn scaled(&self, ms: f64) -> f64 {
        (ms * self.timer_scale + 0.5).floor().max(0.)
    }

    pub fn report_error(&mut self, label: &str, message: &str) {
        self.error_count += 1;
        if self.errors.len() < 50 {
            // MatchInfra.reportError diagnostic cap
            self.errors
                .push(json!({"label":label,"message":message,"stack":null}));
        }
    }
}

impl Match {
    pub fn guard(&mut self, f: impl FnOnce(&mut Self) -> Result<(), String>) {
        if !self.state.disposed
            && let Err(e) = f(self)
        {
            self.state.report_error("guard", &e);
        }
    }

    pub fn later(&mut self, ms: f64, event: MatchEvent) -> Option<u64> {
        if self.state.disposed {
            None
        } else {
            self.clock.set_timeout(event, ms)
        }
    }
    pub fn cancel(&mut self, id: u64) {
        self.clock.clear_timeout(id);
    }

    pub fn next_event(&mut self) -> Option<MatchEvent> {
        if self.state.disposed {
            return None;
        }
        let event = self.clock.run_next()?;
        if matches!(event, MatchEvent::PhaseDeadline) {
            self.phase_timer = None;
        }
        Some(event)
    }

    pub fn set_deadline(&mut self, seconds: Option<f64>, silent: bool) {
        if let Some(id) = self.phase_timer.take() {
            self.cancel(id);
        }
        self.state.deadline = 0.;
        if let Some(seconds) = seconds.filter(|&s| s > 0.) {
            let ms = self.state.scaled(seconds * 1000.);
            self.phase_timer = self.later(ms, MatchEvent::PhaseDeadline);
            if !silent {
                self.state.deadline = self.clock.now() + ms;
            }
        }
    }

    pub fn solo_untimed(&self) -> bool {
        if self.state.is_solo {
            self.gd.config()["version"]["rules"]["soloTimed"] != true || self.solo_unlimited
        } else {
            self.state.lone_human
        }
    }

    pub fn alive_players(&self) -> impl Iterator<Item = &PlayerState> {
        self.players.iter().filter(|p| p.alive)
    }
    pub fn humans(&self) -> impl Iterator<Item = &PlayerState> {
        self.players.iter().filter(|p| p.is_human_active())
    }

    pub fn chess_excluded(&self, rec: &Value) -> bool {
        self.gd.regulation_bond_draw()
            && self.gd.bonds_exclude(
                rec,
                &self
                    .state
                    .disabled_bonds
                    .iter()
                    .chain(&self.state.static_inactive_bonds)
                    .map(String::as_str)
                    .collect(),
            )
    }
    pub fn bond_in_pool(&self, id: &str) -> bool {
        self.pool.entries().any(|(key, _)| {
            self.gd
                .chess(key)
                .is_some_and(|r| array(&r["bonds"]).iter().any(|b| b == id))
        })
    }
    pub fn bond_live(&self, id: &str) -> bool {
        !self.gd.mode_inactive_bonds.contains(id) && self.bond_in_pool(id)
    }
    pub fn bond_disabled_in_draw(&self, id: &str) -> bool {
        self.gd.regulation_bond_draw()
            && self.gd.bond(id).is_some_and(|b| truthy(&b["isCore"]))
            && self.state.disabled_bonds.iter().any(|b| b == id)
    }
    pub fn bond_playable(&self, id: &str) -> bool {
        self.bond_live(id) && !self.bond_disabled_in_draw(id)
    }
    pub fn team_medic_granted(&self) -> bool {
        self.players
            .iter()
            .filter_map(|p| p.band_id.as_deref())
            .any(|id| {
                self.gd
                    .band(id)
                    .and_then(|b| b["effectRef"].as_str())
                    .unwrap_or(id)
                    == "band_amedic"
            })
    }

    pub fn deploy_map_for(&self, ps: &PlayerState, field: Option<&str>) -> DeployMap {
        let field = field.unwrap_or_else(|| self.state.deploy_field_of(ps));
        board::build_deploy_map(
            self.state
                .stage_id
                .as_deref()
                .and_then(|id| self.gd.stage(id)),
            &ps.device_overrides,
            &ps.tile_overrides,
            field,
        )
    }
    pub fn dispatch(&mut self, event: EffectEvent) -> Value {
        if let Some(seat) = self
            .players
            .iter()
            .position(|p| p.player_id == event.player_id)
        {
            self.dispatch_effect(
                seat,
                event.hook,
                event.piece,
                event.holder_uid,
                event.data,
                None,
            )
        } else {
            event.data
        }
    }

    pub fn dispatch_item(
        &mut self,
        player_id: &str,
        item: &Piece,
        holder_uid: Option<u64>,
        hook: &'static str,
        data: Value,
    ) -> Value {
        if let Some(seat) = self.players.iter().position(|p| p.player_id == player_id) {
            let holder = holder_uid
                .and_then(|uid| crate::map_piece(&self.players[seat], uid))
                .cloned();
            self.dispatch_item_effect(seat, item, holder.as_ref(), hook, data)
        } else {
            data
        }
    }
}

#[derive(serde::Serialize)]
pub struct BossGroup<'a> {
    pub wave: &'a Value,
    pub players: &'a [Value],
    pub side: &'static str,
}

impl MatchState {
    pub fn boss_group_of(&self, ps: &PlayerState) -> Option<BossGroup<'_>> {
        let group = array(&self.boss_waves)
            .iter()
            .find(|g| array(&g["players"]).iter().any(|id| id == &ps.player_id))?;
        let players = array(&group["players"]);
        let right = players.get(1).is_some_and(|id| id == &ps.player_id);
        Some(BossGroup {
            wave: &group["wave"],
            players,
            side: if right { "R" } else { "L" },
        })
    }
    pub fn deploy_field_of(&self, ps: &PlayerState) -> &'static str {
        match self.boss_group_of(ps) {
            None => "normal",
            Some(g) if g.side == "R" => "bossR",
            _ => "bossL",
        }
    }
}
