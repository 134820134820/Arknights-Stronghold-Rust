#![recursion_limit = "256"]
pub use simcore_engine::{spec_check, unit_content};
pub use simcore_model::{grid, math, rng, wave_content};
pub mod effect_content {
    pub use simcore_effects::prepare_player;
    pub use simcore_model::effect_content::*;
}
pub mod field;
pub use simcore_season::pack;
mod registry;
pub mod result;
pub mod engine {
    use crate::registry::CONTENT;
    use serde_json::Value;
    use simcore_engine::engine::Battle as Core;

    pub use simcore_engine::spec_check::{BattleInput, FieldData};

    /// A validated field and the season rows selected for it.
    pub struct PreparedBattle<'a> {
        input: BattleInput<'a>,
        data: crate::pack::PackedField,
        effects: &'a Value,
    }

    impl PreparedBattle<'_> {
        pub fn kind(&self) -> crate::spec_check::BattleKind {
            self.input.kind
        }

        pub fn build(&self) -> Result<Battle, String> {
            Battle::from_input(&self.input, self.data.rows(), self.effects)
        }
    }

    pub struct Battle(Core);
    impl Battle {
        /// Preserve the public driver interface while the engine itself latches runtime faults.
        pub fn step(&mut self) -> Result<(), String> {
            self.0.advance_tick();
            match self.fault() {
                Some(fault) => Err(format!("unsupported {fault}")),
                None => Ok(()),
            }
        }

        pub fn new(spec: &Value, data: &Value) -> Result<Self, String> {
            Self::build(spec, data)
        }
        pub fn build(spec: &Value, data: &Value) -> Result<Self, String> {
            Self::with_tables(spec, data, &data["effect"])
        }
        pub fn with_tables(spec: &Value, data: &Value, effects: &Value) -> Result<Self, String> {
            Core::with_registry(CONTENT, spec, data, effects).map(Self)
        }

        pub fn prepare<'a>(
            spec: &'a Value,
            pack: &'a crate::pack::Pack,
        ) -> Result<PreparedBattle<'a>, String> {
            let input = crate::spec_check::decode(spec)?;
            Self::prepare_input(input, pack)
        }

        pub(crate) fn prepare_input<'a>(
            input: BattleInput<'a>,
            pack: &'a crate::pack::Pack,
        ) -> Result<PreparedBattle<'a>, String> {
            let data = pack.resolve_input(&input)?;
            Ok(PreparedBattle {
                input,
                data,
                effects: pack.effects(),
            })
        }

        pub fn from_input(
            input: &BattleInput,
            data: FieldData,
            effects: &Value,
        ) -> Result<Self, String> {
            Core::from_input(CONTENT, input, data, effects).map(Self)
        }
        pub fn tick(&self) -> u32 {
            self.0.tick
        }
        pub fn result(&self) -> Option<&Value> {
            self.0.result.as_ref()
        }
        pub fn take_result(&mut self) -> Option<crate::result::BattleResult> {
            self.0.result.take().map(Into::into)
        }
        pub fn take_settlement(&mut self) -> Option<crate::result::FieldSettlement> {
            let result = self.take_result()?;
            Some(crate::result::FieldSettlement::new(
                result,
                self.0.player_ids(),
            ))
        }

        pub fn progress(&self) -> [u32; 4] {
            self.0.progress()
        }
        pub fn enable_match_events(&mut self) {
            self.0.enable_match_events();
        }
        pub fn take_match_events(&mut self) -> Vec<Value> {
            self.0.take_match_events()
        }
        pub fn set_match_pool_hp(&mut self, hp: f64) -> Result<(), String> {
            self.0.set_match_pool_hp(hp)
        }
        pub fn force_end(&mut self, reason: &str) {
            self.0.force_end(reason);
        }
        pub fn counted_leaks(&self, player: &str) -> usize {
            self.0.counted_leaks(player)
        }
        /// Project the current results without ending the battle or firing end hooks.
        pub fn provisional_result(&self) -> Value {
            self.0.provisional_result()
        }
        pub fn state(&self) -> Value {
            self.0.state()
        }
        pub fn dump(&self) -> Value {
            self.0.dump()
        }
        pub fn fault(&self) -> Option<&str> {
            self.0.fault()
        }
    }
}
