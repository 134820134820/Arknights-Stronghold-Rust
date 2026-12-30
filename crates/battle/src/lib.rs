//! One battlefield: its input, content registration, and settlement.
#![recursion_limit = "256"]
pub use simcore_engine::spec_check;
pub mod field;
pub use simcore_season::pack;
mod registry;
pub mod result;

pub mod engine {
    use crate::registry::CONTENT;
    use serde_json::Value;
    use simcore_engine::{engine::{Battle as Core, Flag}, spec_check::BattleInput};

    /// A validated field and the season rows selected for it.
    pub struct PreparedBattle<'a> {
        input: BattleInput<'a>,
        data: simcore_season::field::FieldRows,
        effects: &'a std::sync::Arc<Value>,
    }

    impl PreparedBattle<'_> {
        pub fn kind(&self) -> crate::spec_check::BattleKind {
            self.input.kind
        }

        pub fn build(&self) -> Result<Battle, String> {
            Core::from_closed_roster(CONTENT, &self.input, &self.data, self.effects).map(Battle)
        }
    }

    /// One unit on the field. `x` counts columns and `y` rows; `uid` is the caller's own number of a piece.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Unit<'a> {
        pub id: usize,
        pub key: &'a str,
        pub uid: &'a Value,
        pub enemy: bool,
        pub x: f64,
        pub y: f64,
        pub hp: f64,
        pub max_hp: f64,
    }

    pub struct Battle(pub(super) Core);
    impl Battle {
        /// Propagate content faults at the tick where they occur.
        pub fn step(&mut self) -> Result<(), String> {
            self.0.advance_tick();
            match self.fault() {
                Some(fault) => Err(format!("unsupported {fault}")),
                None => Ok(()),
            }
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
                effects: pack.shared_effects(),
            })
        }

        pub fn tick(&self) -> u32 {
            self.0.tick
        }
        /// What one tick passes: 1/30 s, or 0.05 s in a leader fight.
        pub fn frame(&self) -> simcore_engine::engine::Frame {
            self.0.frame()
        }
        /// Whether to check the battle for work wrongly skipped. See `simcore_engine::engine::Battle::audit`.
        pub fn audit(&mut self, on: bool) {
            self.0.audit(on);
        }
        pub fn result(&self) -> Option<&Value> {
            self.0.result.as_ref()
        }
        pub fn take_settlement(&mut self) -> Option<crate::result::FieldSettlement> {
            let result = self.0.result.take()?.into();
            Some(crate::result::FieldSettlement::new(
                result,
                self.0.player_ids(),
            ))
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
        /// The units standing on the field, in the order they came.
        pub fn units(&self) -> Vec<Unit<'_>> {
            let shown = self.0.actors().iter().enumerate().filter(|(_, a)| a.is_alive() && !a.is_hidden());
            shown
                .map(|(id, a)| Unit {
                    id,
                    key: a.key(),
                    uid: a.uid(),
                    enemy: a.is_enemy(),
                    x: a.x,
                    y: a.y,
                    hp: a.hp(),
                    max_hp: a.max_hp(),
                })
                .collect()
        }
        /// Whether something other than its route moves the unit: fear, an attraction, a push or a pull, or whoever holds
        /// it, beside whom it is made to stand.
        pub fn led_off_route(&self, unit: usize) -> bool {
            let a = &self.0.actors()[unit];
            a.flag(Flag::Fear) || a.flag(Flag::Attract) || a.is_unbalanced() || a.blocker().is_some()
        }
        pub fn dump(&self) -> Value {
            self.0.dump()
        }
        pub fn fault(&self) -> Option<&str> {
            self.0.fault()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{engine::Battle, pack::Pack};
    use serde_json::{Value, json};

    #[test]
    fn opening_devices_skip_non_combat_prep_and_bag_tiles() {
        let mut cells = vec![128u64; 399];
        let mut keys = vec![json!("tile_floor"); 399];
        keys[5] = json!("tile_achand");
        keys[6] = json!("tile_achand");
        keys[26] = json!("tile_acbag");
        cells[68] = 208; // (3, 5): normal combat tile
        let pack_val = json!({
            "format": 2,
            "version": "act3autochess@V3_1_1",
            "defs": [{
                "charId": "char_test",
                "attackWindup": {"default": {"T": 1, "wait": 0, "mas": 1, "group": 1, "projectile": "bolt"}},
                "skill": {
                    "trigger": {"conditions": ["ALWAYS"]}, "beginAnim": 0.5,
                    "layers": [{"attribute": "ATK", "layer": "ADDITION", "key": "atk", "component": "A"}]
                },
                "passiveLayers": [{"attribute": "ATK", "layer": "ADDITION", "key": "atk", "part": "1"}]
            }],
            "effect": {},
            "stages": {
                "test_m03": {
                    "rows": 19,
                    "cols": 21,
                    "cells": cells,
                    "keys": keys,
                    "special": vec![Value::Null; 399],
                    "tileTerrain": vec![Value::Null; 399],
                    "stageSpecial": {},
                    "mapChars": [],
                    "devices": [
                        {"key": "trap_1105_accrate", "role": "crate", "row": 0, "col": 5, "active": true},
                        {"key": "trap_platform", "role": "platform", "row": 1, "col": 5, "active": true},
                        {"key": "trap_mound", "role": "mound", "row": 0, "col": 6, "active": true},
                        {"key": "trap_1105_accrate", "role": "crate", "row": 3, "col": 5, "active": true}
                    ],
                    "bossPortalPickup": false
                }
            },
            "bottomUp": {},
            "effects": {},
            "unit": {},
            "token": {},
            "wave": {"enemy": {
                "maxHp": 2500, "atk": 100, "def": 0, "res": 0, "aspd": 100, "bat": 2,
                "rangeRadius": 0, "moveSpeed": 1, "massLevel": 1, "lpr": 1, "tauntLevel": 0,
                "epResistance": 0, "epDamageResistance": 0, "hpRecoveryPerSec": 0,
                "attackTiming": {"T": 1, "wait": 0, "mas": 1}
            }},
            "bossBranches": {},
            "children": {}
        });
        let pack = Pack::parse(&serde_json::to_vec(&pack_val).unwrap()).expect("parse pack");
        let spec = json!({
            "kind": "normal",
            "version": "act3autochess@V3_1_1",
            "seed": 1,
            "stageId": "test_m03",
            "rect": {"r0": 0, "r1": 4, "c0": 4, "c1": 7},
            "players": [{"playerId": "p0", "units": []}],
            "spawns": []
        });
        let mut battle = Battle::prepare(&spec, &pack)
            .expect("prepare")
            .build()
            .expect("build");
        battle.step().expect("step");
        let dump = battle.dump();
        let devices: Vec<(&str, i64, i64)> = dump["actors"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                (
                    a["defId"].as_str().unwrap_or(""),
                    a["y"].as_f64().unwrap_or(-1.).round() as i64,
                    a["x"].as_f64().unwrap_or(-1.).round() as i64,
                )
            })
            .collect();
        assert_eq!(devices, vec![("trap_1105_accrate", 3, 5)]);
    }
}
