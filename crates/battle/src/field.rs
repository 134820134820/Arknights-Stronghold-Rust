//! The input of one battle: a shared header with separate seats, spawns and seed.
use crate::{engine::Battle, pack::Pack};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct FieldInput {
    header: Arc<Value>,
    seed: u32,
    players: Arc<Vec<Value>>,
    spawns: Arc<Vec<Value>>,
}

impl FieldInput {
    pub fn new(
        header: Arc<Value>,
        seed: u32,
        players: Arc<Vec<Value>>,
        spawns: Arc<Vec<Value>>,
    ) -> Self {
        Self {
            header,
            seed,
            players,
            spawns,
        }
    }

    pub fn prepare<'a>(
        &'a self,
        pack: &'a Pack,
    ) -> Result<crate::engine::PreparedBattle<'a>, String> {
        let input =
            crate::spec_check::decode_native(&self.header, self.seed, &self.players, &self.spawns)?;
        Battle::prepare_input(input, pack)
    }

    /// Everything but the seed, the players and the spawns.
    pub fn header(&self) -> &Value {
        &self.header
    }
    pub fn seed(&self) -> u32 {
        self.seed
    }
    pub fn players(&self) -> &[Value] {
        &self.players
    }
    pub fn spawns(&self) -> &[Value] {
        &self.spawns
    }
}
