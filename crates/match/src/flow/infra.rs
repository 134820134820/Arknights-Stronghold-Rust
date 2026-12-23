use crate::{
    array,
    board::{self, DeployMap},
    match_state::{Match, MatchState},
    player_state::{Piece, PlayerState},
    truthy,
};
use serde::Serialize;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

/// A match and its forks share only the fixed terrain of the original stage.
/// Never cache device overrides, changed tiles or temporary blocked cells.
pub(crate) struct BaseMaps {
    data: Arc<crate::gamedata::GameData>,
    stage: Option<String>,
    fields: [OnceLock<DeployMap>; board::DEPLOY_FIELDS.len()],
}

impl BaseMaps {
    pub(crate) fn new(data: &Arc<crate::gamedata::GameData>, state: &MatchState) -> Self {
        Self {
            data: data.clone(),
            stage: state.stage_id.clone(),
            fields: Default::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EffectEvent {
    pub hook: &'static str,
    pub piece: Option<Piece>,
    pub data: Value,
}

impl MatchState {
    pub fn next_uid(&mut self) -> u64 {
        self.uid_seq += 1;
        self.uid_seq
    }
}

impl Match {
    pub fn alive_players(&self) -> impl Iterator<Item = &PlayerState> {
        self.players.iter().filter(|p| p.alive)
    }
    pub fn chess_excluded(&self, rec: &Value) -> bool {
        self.gd.bonds_exclude(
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
    pub fn bond_playable(&self, id: &str) -> bool {
        self.bond_live(id)
            && !(self.gd.bond(id).is_some_and(|b| truthy(&b["isCore"]))
                && self.state.disabled_bonds.iter().any(|b| b == id))
    }
    pub fn deploy_map_for(&self, ps: &PlayerState, field: Option<&str>) -> DeployMap {
        let field = field.unwrap_or_else(|| self.state.deploy_field_of(ps));
        let build = || {
            board::build_deploy_map(
                self.state
                    .stage_id
                    .as_deref()
                    .and_then(|id| self.gd.stage(id)),
                &ps.device_overrides,
                &ps.tile_overrides,
                field,
            )
        };
        if Arc::ptr_eq(&self.base_maps.data, &self.gd)
            && self.base_maps.stage == self.state.stage_id
            && ps
                .device_overrides
                .as_object()
                .is_some_and(|m| m.is_empty())
            && ps.tile_overrides.as_object().is_some_and(|m| m.is_empty())
            && let Some(i) = board::DEPLOY_FIELDS.iter().position(|&f| f == field)
        {
            return self.base_maps.fields[i].get_or_init(build).clone();
        }
        build()
    }
    pub(crate) fn dispatch_queued(&mut self, seat: usize, events: Vec<EffectEvent>) {
        for event in events {
            self.dispatch_effect(seat, event.hook, event.piece, event.data);
        }
    }
}

#[derive(Serialize)]
pub struct BossGroup<'a> {
    #[serde(skip)]
    pub(crate) index: usize,
    pub wave: &'a Value,
    pub players: &'a [Value],
    pub side: &'static str,
}

impl MatchState {
    pub fn boss_group_of(&self, ps: &PlayerState) -> Option<BossGroup<'_>> {
        let (index, group) = array(&self.boss_waves)
            .iter()
            .enumerate()
            .find(|(_, g)| array(&g["players"]).iter().any(|id| id == &ps.player_id))?;
        let players = array(&group["players"]);
        let right = players.get(1).is_some_and(|id| id == &ps.player_id);
        Some(BossGroup {
            index,
            wave: &group["wave"],
            players,
            side: if right { "R" } else { "L" },
        })
    }
    pub fn deploy_field_of(&self, ps: &PlayerState) -> &'static str {
        if let Some(observed) = ps.observed_field {
            return observed;
        }
        match self.boss_group_of(ps) {
            None => "normal",
            Some(g) if g.side == "R" => "bossR",
            _ => "bossL",
        }
    }
}
