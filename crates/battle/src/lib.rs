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
    use simcore_engine::{engine::Battle as Core, spec_check::BattleInput};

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
                "attackWindup": {"default": {"T": 1, "wait": 0, "mas": 1}},
                "skill": {"trigger": {"conditions": ["ALWAYS"]}}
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
            "wave": {},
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

    fn test_pack(unit_map: Value, defs: Value, effect: Value, wave: Value) -> Pack {
        let cells = vec![213u64; 399];
        let keys = vec![json!("tile_floor"); 399];
        let pack_val = json!({
            "format": 2,
            "version": "act3autochess@V3_1_1",
            "defs": defs,
            "effect": effect,
            "stages": {
                "test_stage": {
                    "rows": 19,
                    "cols": 21,
                    "cells": cells,
                    "keys": keys,
                    "special": vec![Value::Null; 399],
                    "tileTerrain": vec![Value::Null; 399],
                    "stageSpecial": {},
                    "mapChars": [],
                    "devices": [],
                    "bossPortalPickup": false
                }
            },
            "bottomUp": {},
            "effects": {},
            "units": unit_map,
            "tokens": {},
            "wave": wave,
            "bossBranches": {},
            "children": {}
        });
        Pack::parse(&serde_json::to_vec(&pack_val).unwrap()).expect("parse pack")
    }

    fn op_def(id: &str, pos: &str, atk: f64, range_grid: Value, bonds: Value) -> Value {
        json!({
            "id": id,
            "name": id,
            "profession": if pos == "RANGED" { "SNIPER" } else { "WARRIOR" },
            "subProf": if pos == "RANGED" { "fastshot" } else { "fighter" },
            "position": pos,
            "applyWay": pos,
            "bonds": bonds,
            "synergies": bonds,
            "rangeGrid": range_grid,
            "stats": {
                "maxHp": 5000, "atk": atk, "def": 100, "res": 0, "aspd": 100, "bat": 1.0,
                "blockCnt": if pos == "MELEE" { 2 } else { 1 }, "cost": 0, "respawnTime": 10,
                "spRecovery": 1, "tauntLevel": 0, "massLevel": 0, "hpRecoveryPerSec": 0
            },
            "attackWindup": {"default": {"T": 1, "wait": 0, "mas": 1}},
            "skill": {
                "id": "skcom_atk_up[3]", "skillType": "AUTO", "spType": "time", "spCost": 20, "initSp": 0,
                "duration": 5.0, "maxCharges": 1, "bb": {"atk": 0.1},
                "trigger": {"conditions": ["ALWAYS"]}
            },
            "skillText": {"genericKind": "duration"},
            "namedTalents": []
        })
    }

    fn unit_entry(def_idx: usize) -> Value {
        let row = json!({"index": def_idx});
        json!({
            "skills": [0],
            "defaultSkill": 0,
            "modules": [""],
            "defaultModule": "",
            "rows": [row.clone(), row.clone(), row.clone(), row.clone(), row.clone(), row]
        })
    }

    fn step_secs(battle: &mut Battle, secs: f64) {
        let ticks = (secs * 30.0).round() as usize;
        for _ in 0..ticks {
            battle.step().expect("battle step");
        }
    }

    #[test]
    fn victoria6_golden_fusion_items_and_lolo_tier6_shadow_sharing() {
        let mut u0 = op_def("vic0", "MELEE", 1000.0, json!([[0, 0], [0, 1]]), json!(["victoriaShip"]));
        u0["skill"]["initSp"] = json!(19);
        u0["skill"]["spCost"] = json!(20);
        let u1 = op_def("vic1", "MELEE", 1000.0, json!([[0, 0], [0, 1]]), json!(["victoriaShip"]));
        let eq = json!({
            "chess_item_6_05_e_a": {"active": true, "tier": 6, "isGolden": true, "buffs": [{"key": "env_gbuff_new_with_verify", "bbKey": "attr_common_global_buff", "p": {"atk": 0.1}}]},
            "chess_item_6_01_e_a": {"active": true, "tier": 6, "behavior": "eff_acarm117", "buffs": [{"key": "env_gbuff_new_with_verify", "bbKey": "attr_common_global_buff", "p": {"atk": 0.25}}]},
            "chess_item_6_09_e_a": {"active": true, "tier": 6, "buffs": [{"key": "env_gbuff_new_with_verify", "bbKey": "act3autochess_equip_acarm153_global_buff", "p": {"atk": 0.3, "attack_speed": 15, "hp_ratio_base": 0.01, "can_double": 1}}]},
            "chess_item_6_11_e_a": {"active": true, "tier": 6, "behavior": "eff_acarm155", "buffs": [{"key": "env_gbuff_new_with_verify", "bbKey": "act1autochess_equip_acarm079_global_buff", "p": {"atk_per_hammer": 0.2, "attack_speed": 10, "damage_scale": 0.1, "undeadable_duration": 5.0, "prob": 0.0, "disarmed_duration": 2.0}}]}
        });
        let pack = test_pack(
            json!({"vic0": unit_entry(0), "vic1": unit_entry(1)}),
            json!([u0, u1]),
            json!({
                "equipment": eq,
                "synergies": {
                    "victoriaShip": {
                        "core": true, "thresholds": [3, 6], "effect_id": "bondeffect_victoria",
                        "buffs": [{"key": "env_gbuff_new", "bbKey": "act1autochess_bond_eff_victoria", "p": {"power_bond_char_cnt": 6, "damage_scale_base": 0.0, "damage_scale_per_stack": 0.0, "atk_normal_equip": 0.4, "atk_golden_equip": 0.4}}]
                    }
                },
                "units": {"vic0": {"position": "MELEE", "synergies": ["victoriaShip"]}, "vic1": {"position": "MELEE", "synergies": ["victoriaShip"]}}
            }),
            json!({"mob": {"key": "mob", "maxHp": 50000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null}}),
        );

        // 1. 6-Victoria golden _a tier-6 fusion item grants +0.8 ATK (normal 0.4 + golden 0.4)
        let spec_gold = json!({
            "kind": "normal", "version": "act3autochess@V3_1_1", "seed": 1, "stageId": "test_stage",
            "rect": {"r0": 0, "r1": 6, "c0": 0, "c1": 10}, "flags": {"startOpCooldown": 0.0, "leadIn": 0.0},
            "players": [{
                "playerId": "p0", "coords": "field",
                "bonds": {"victoriaShip": {"active": true, "count": 6, "tier": 2, "layers": 0}},
                "goldenItems": ["chess_item_6_05_e_a"],
                "units": [{"kind": "chess", "chessId": "vic0", "row": 2, "col": 2, "dir": "RIGHT", "items": ["chess_item_6_05_e_a"]}]
            }],
            "spawns": [{"time": 0.0, "enemyKey": "mob", "route": {"motion": "WALK", "start": [2, 3], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}}]
        });
        let mut bg = Battle::prepare(&spec_gold, &pack).unwrap().build().unwrap();
        bg.step().unwrap();
        let atk_bonus = bg.0.actors()[0]
            .buffs()
            .iter()
            .find(|b| b.key == "bond:victoria:atk")
            .and_then(|b| b.mods()["atkPct"].as_f64())
            .unwrap_or(0.0);
        assert!((atk_bonus - 0.8).abs() < 1e-6, "6-Victoria _a golden item must grant +0.8 ATK (got {atk_bonus})");

        // 2. Lolo (bondeffect_victoria_2) shares tier-6 combat items (6_01, 6_09, 6_11) and disposes cleanly on expiry
        let mut lolo_u0 = op_def("vic0", "MELEE", 1000.0, json!([[0, 0], [0, 1]]), json!(["victoriaShip"]));
        lolo_u0["skill"]["initSp"] = json!(19);
        lolo_u0["skill"]["spCost"] = json!(20);
        let pack_lolo = test_pack(
            json!({"vic0": unit_entry(0), "vic1": unit_entry(1)}),
            json!([lolo_u0, op_def("vic1", "MELEE", 1000.0, json!([[0, 0], [0, 1]]), json!(["victoriaShip"]))]),
            json!({
                "equipment": eq,
                "synergies": {
                    "victoriaShip": {
                        "core": true, "thresholds": [3, 6], "effect_id": "bondeffect_victoria_2",
                        "buffs": [{"key": "env_gbuff_new", "bbKey": "act1autochess_bond_eff_victoria", "p": {"power_bond_char_cnt": 6, "damage_scale_base": 0.0, "damage_scale_per_stack": 0.0, "share_equip_duration_base": 3.0, "share_equip_duration_per_stack": 0.0, "share_equip_duration_max": 3.0}}]
                    }
                },
                "units": {"vic0": {"position": "MELEE", "synergies": ["victoriaShip"]}, "vic1": {"position": "MELEE", "synergies": ["victoriaShip"]}}
            }),
            json!({"mob": {"key": "mob", "maxHp": 50000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null}}),
        );
        let spec_lolo = json!({
            "kind": "normal", "version": "act3autochess@V3_1_1", "seed": 1, "stageId": "test_stage",
            "rect": {"r0": 0, "r1": 6, "c0": 0, "c1": 10}, "flags": {"startOpCooldown": 0.0, "leadIn": 0.0},
            "players": [{
                "playerId": "p0", "coords": "field",
                "bonds": {"victoriaShip": {"active": true, "count": 6, "tier": 2, "layers": 0}},
                "bondEffectOverrides": {"victoriaShip": "bondeffect_victoria_2"},
                "units": [
                    {"kind": "chess", "chessId": "vic0", "row": 2, "col": 2, "dir": "RIGHT", "items": ["chess_item_6_01_e_a", "chess_item_6_09_e_a", "chess_item_6_11_e_a"]},
                    {"kind": "chess", "chessId": "vic1", "row": 3, "col": 2, "dir": "RIGHT", "items": []}
                ]
            }],
            "spawns": [{"time": 0.0, "enemyKey": "mob", "route": {"motion": "WALK", "start": [2, 3], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}}]
        });
        let mut bl = Battle::prepare(&spec_lolo, &pack_lolo).unwrap().build().unwrap();
        bl.step().unwrap();
        let atk_before = bl.0.actors()[1].attack();
        step_secs(&mut bl, 2.0);
        assert!(
            bl.0.actors()[1].attack() > atk_before + 500.0,
            "Lolo must share tier-6 items onto vic1 (before={atk_before}, after={}, vic0_alive={}, vic0_active={}, vic1_buffs={:?})",
            bl.0.actors()[1].attack(),
            bl.0.actors()[0].is_alive(),
            bl.0.actors()[0].active,
            bl.0.actors()[1].buffs().iter().map(|b| b.key.as_str()).collect::<Vec<_>>()
        );
        step_secs(&mut bl, 4.0);
        assert!((bl.0.actors()[1].attack() - atk_before).abs() < 1e-3, "Lent tier-6 items must cleanly expire on vic1");
    }

    #[test]
    fn harmony_receives_lethania6_chorus_aura_and_raid_early_revive_respects_jump_gate() {
        // 1. Harmony (maniShip) receives 6-Lethania Chorus +20 ASPD aura
        let u_leth = op_def("leth0", "RANGED", 1000.0, json!([[0, 0], [0, 1], [0, 2]]), json!(["lethaniaShip"]));
        let u_mani = op_def("mani0", "RANGED", 1000.0, json!([[0, 0], [0, 1], [0, 2]]), json!(["maniShip"]));
        let pack_l = test_pack(
            json!({"leth0": unit_entry(0), "mani0": unit_entry(1)}),
            json!([u_leth, u_mani]),
            json!({
                "equipment": {},
                "synergies": {
                    "lethaniaShip": {
                        "core": true, "thresholds": [3, 6], "effect_id": "bondeffect_lethania",
                        "summons": {
                            "enemy_9025_aclts": {"key": "enemy_9025_aclts", "talents": {"bb": {"Bleeding.interval": 99.0, "Bleeding.hp_ratio": 0.0}}},
                            "enemy_9026_acltm": {"key": "enemy_9026_acltm", "talents": {"bb": {"Bleeding.interval": 99.0, "Bleeding.hp_ratio": 0.0}}}
                        },
                        "buffs": [{"key": "env_gbuff_new", "bbKey": "act3autochess_bond_eff_lethania", "p": {"power_bond_char_cnt": 6, "atk_base": 0.0, "atk_per_stack": 0.0, "summon_prob_base": 1.0, "summon_prob_max": 1.0, "big_prob_base": 1.0, "big_prob_max": 1.0, "summon_cnt_max_1": 10, "summon_cnt_max_2": 20}}]
                    }
                },
                "units": {"leth0": {"position": "RANGED", "synergies": ["lethaniaShip"]}, "mani0": {"position": "RANGED", "synergies": ["maniShip"]}}
            }),
            json!({
                "mob_1k": {"key": "mob_1k", "maxHp": 1000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null},
                "mob_50k": {"key": "mob_50k", "maxHp": 50000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null}
            }),
        );
        let spec_l = json!({
            "kind": "normal", "version": "act3autochess@V3_1_1", "seed": 1, "stageId": "test_stage",
            "rect": {"r0": 0, "r1": 6, "c0": 0, "c1": 10}, "flags": {"startOpCooldown": 0.0, "leadIn": 0.0},
            "players": [{
                "playerId": "p0", "coords": "field",
                "bonds": {"lethaniaShip": {"active": true, "count": 6, "tier": 2, "layers": 0}, "maniShip": {"active": true, "count": 1, "tier": 1, "layers": 0}},
                "units": [
                    {"kind": "chess", "chessId": "leth0", "row": 2, "col": 2, "dir": "RIGHT"},
                    {"kind": "chess", "chessId": "mani0", "row": 3, "col": 2, "dir": "RIGHT"}
                ]
            }],
            "spawns": [
                {"time": 0.0, "enemyKey": "mob_1k", "route": {"motion": "WALK", "start": [2, 5], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}},
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [5, 8], "end": [5, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}}
            ]
        });
        let mut bl = Battle::prepare(&spec_l, &pack_l).unwrap().build().unwrap();
        step_secs(&mut bl, 1.5);
        assert!(bl.0.actors()[2].is_alive(), "mob_1k must have spawned before kill");
        bl.0.deal_damage(2, simcore_engine::engine::DamageEvent::new(Some(0), simcore_model::combat::DamageType::True, 5000.0));
        step_secs(&mut bl, 0.2);
        let mani_aura = bl.0.actors()[1]
            .buffs()
            .iter()
            .find(|b| b.key == "bond:lethania:aura")
            .and_then(|b| b.mods()["aspd"].as_f64())
            .unwrap_or(0.0);
        assert!(
            (mani_aura - 20.0).abs() < 1e-6,
            "Harmony unit must receive 6-Lethania Chorus +20 ASPD aura (got {mani_aura}, actors={:?}, leth_buffs={:?}, mani_buffs={:?})",
            bl.0.actors().iter().map(|a| (a.key(), a.is_alive(), a.hp())).collect::<Vec<_>>(),
            bl.0.actors()[0].buffs().iter().map(|b| b.key.as_str()).collect::<Vec<_>>(),
            bl.0.actors()[1].buffs().iter().map(|b| b.key.as_str()).collect::<Vec<_>>()
        );

        // 2. Raid EarlyRevive must NOT unconditionally jump when an enemy is in range and skill is not ready/idle
        let mut u_raid = op_def("raid0", "MELEE", 10.0, json!([[0, 0], [0, 1], [0, 2]]), json!(["raidShip"]));
        u_raid["charId"] = json!("enemy_raid0");
        u_raid["skill"]["spCost"] = json!(99);
        u_raid["skill"]["initSp"] = json!(0);
        let pack_r = test_pack(
            json!({"raid0": unit_entry(0)}),
            json!([u_raid]),
            json!({
                "equipment": {},
                "synergies": {
                    "raidShip": {
                        "core": false, "thresholds": [2], "effect_id": "bondeffect_raid",
                        "buffs": [{"key": "env_gbuff_new", "bbKey": "act3autochess_bond_eff_raid", "p": {"base_atk": 0.0, "atk_per_stack": 0.0, "base_max_hp": 0.0, "max_hp_per_stack": 0.0, "base_attack_speed": 0.0, "attack_speed_per_stack": 0.0, "cnt": 2, "duration": 3.0, "atk": 0.0, "attack_speed": 0.0}}]
                    }
                },
                "units": {"raid0": {"position": "MELEE", "synergies": ["raidShip"]}}
            }),
            json!({"mob_50k": {"key": "mob_50k", "maxHp": 50000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null}}),
        );
        let spec_r = json!({
            "kind": "normal", "version": "act3autochess@V3_1_1", "seed": 1, "stageId": "test_stage",
            "rect": {"r0": 0, "r1": 12, "c0": 0, "c1": 10}, "flags": {"startOpCooldown": 0.0, "leadIn": 0.0},
            "players": [{
                "playerId": "p0", "coords": "field",
                "bonds": {"raidShip": {"active": true, "count": 2, "tier": 1, "layers": 0}},
                "units": [{"kind": "chess", "chessId": "raid0", "row": 10, "col": 4, "dir": "RIGHT"}]
            }],
            "spawns": [
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [10, 6], "end": [10, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}},
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [1, 4], "end": [1, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}}
            ]
        });
        let mut br = Battle::prepare(&spec_r, &pack_r).unwrap().build().unwrap();
        br.step().unwrap();
        br.0.deal_damage(0, simcore_engine::engine::DamageEvent::new(None, simcore_model::combat::DamageType::True, 99999.0));
        br.step().unwrap();
        assert!(br.0.redeploy_operator(0, Some((10, 4)), Some(0.0)));
        step_secs(&mut br, 2.0);
        assert_eq!(br.0.actors()[0].tile(), (10, 4), "Early-revived Raid unit with enemy in range must not unconditionally jump");
    }

    #[test]
    fn precision_scope_includes_exact_distance_3_and_arcane_circle_does_not_leak_silence_to_summons() {
        let mut snp = op_def("snp0", "RANGED", 1000.0, json!([[0, 0], [0, 1], [0, 2], [0, 3], [0, 4]]), json!(["lethaniaShip"]));
        snp["stats"]["bat"] = json!(1.0);
        let eq = json!({
            "chess_item_3_02_e_a": {"active": true, "tier": 3, "behavior": "eff_acarm063", "buffs": [{"key": "env_gbuff_new_with_verify", "bbKey": "act1autochess_equip_acarm063_global_buff", "p": {"radius": 3.0, "damage_scale": 1.3}}]},
            "chess_item_3_07_e_a": {"active": true, "tier": 3, "buffs": [{"key": "env_gbuff_new_with_verify", "bbKey": "silence_attachment", "p": {"silence": 5.0}}]}
        });
        let wave = json!({
            "mob_1k": {"key": "mob_1k", "maxHp": 1000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null},
            "mob_50k": {"key": "mob_50k", "maxHp": 50000, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 99.0, "moveSpeed": 0.0, "hooks": [], "ability": null}
        });
        let pack = test_pack(
            json!({"snp0": unit_entry(0)}),
            json!([snp]),
            json!({
                "equipment": eq,
                "synergies": {
                    "lethaniaShip": {
                        "core": true, "thresholds": [3, 6], "effect_id": "bondeffect_lethania",
                        "summons": {
                            "enemy_9025_aclts": {"key": "enemy_9025_aclts", "talents": {"bb": {"Bleeding.interval": 99.0, "Bleeding.hp_ratio": 0.0}}},
                            "enemy_9026_acltm": {"key": "enemy_9026_acltm", "talents": {"bb": {"Bleeding.interval": 99.0, "Bleeding.hp_ratio": 0.0}}}
                        },
                        "buffs": [{"key": "env_gbuff_new", "bbKey": "act3autochess_bond_eff_lethania", "p": {"power_bond_char_cnt": 6, "atk_base": 0.0, "atk_per_stack": 0.0, "summon_prob_base": 1.0, "summon_prob_max": 1.0, "big_prob_base": 0.0, "summon_cnt_max_1": 10, "summon_cnt_max_2": 20}}]
                    }
                },
                "units": {"snp0": {"position": "RANGED", "synergies": ["lethaniaShip"]}}
            }),
            wave,
        );

        // 1. Precision Scope 3_02 includes exact distance 3.0 (1.3x) while distance 2.0 stays 1.0x
        let spec_s = json!({
            "kind": "normal", "version": "act3autochess@V3_1_1", "seed": 1, "stageId": "test_stage",
            "rect": {"r0": 0, "r1": 6, "c0": 0, "c1": 10}, "flags": {"startOpCooldown": 0.0, "leadIn": 0.0},
            "players": [{"playerId": "p0", "coords": "field", "units": [
                {"kind": "chess", "chessId": "snp0", "row": 2, "col": 2, "dir": "RIGHT", "items": ["chess_item_3_02_e_a"]}
            ]}],
            "spawns": [
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [2, 5], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}},
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [2, 4], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}}
            ]
        });
        let mut bs = Battle::prepare(&spec_s, &pack).unwrap().build().unwrap();
        step_secs(&mut bs, 0.2);
        let e_dist3 = bs.0.actors().iter().position(|a| a.is_enemy() && (a.position().0 - 5.0).abs() < 0.1).unwrap();
        let e_dist2 = bs.0.actors().iter().position(|a| a.is_enemy() && (a.position().0 - 4.0).abs() < 0.1).unwrap();
        let dealt3 = bs.0.deal_damage(e_dist3, simcore_engine::engine::DamageEvent::new(Some(0), simcore_model::combat::DamageType::Phys, 1000.0));
        let dealt2 = bs.0.deal_damage(e_dist2, simcore_engine::engine::DamageEvent::new(Some(0), simcore_model::combat::DamageType::Phys, 1000.0));
        assert!((dealt3 - 1300.0).abs() < 1e-3, "3_02 scope at exact distance 3.0 must deal 1.3x (got {dealt3})");
        assert!((dealt2 - 1000.0).abs() < 1e-3, "3_02 scope at distance 2.0 must stay 1.0x (got {dealt2})");

        // 2. Arcane Circle 3_07 applies Silence on holder attacks, NOT on unrelated enemy_-prefixed ally summons
        let spec_a = json!({
            "kind": "normal", "version": "act3autochess@V3_1_1", "seed": 1, "stageId": "test_stage",
            "rect": {"r0": 0, "r1": 6, "c0": 0, "c1": 10}, "flags": {"startOpCooldown": 0.0, "leadIn": 0.0},
            "players": [{
                "playerId": "p0", "coords": "field",
                "bonds": {"lethaniaShip": {"active": true, "count": 3, "tier": 1, "layers": 0}},
                "units": [
                    {"kind": "chess", "chessId": "snp0", "row": 0, "col": 0, "dir": "RIGHT", "items": ["chess_item_3_07_e_a"]}
                ]
            }],
            "spawns": [
                {"time": 0.0, "enemyKey": "mob_1k", "route": {"motion": "WALK", "start": [2, 5], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}},
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [2, 5], "end": [2, 0], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}},
                {"time": 0.0, "enemyKey": "mob_50k", "route": {"motion": "WALK", "start": [0, 2], "end": [0, 9], "checkpoints": [{"type": "WAIT_FOR_SECONDS", "time": 99.0}]}}
            ]
        });
        let mut ba = Battle::prepare(&spec_a, &pack).unwrap().build().unwrap();
        step_secs(&mut ba, 0.2);
        ba.0.deal_damage(1, simcore_engine::engine::DamageEvent::new(Some(0), simcore_model::combat::DamageType::True, 5000.0));
        step_secs(&mut ba, 2.0);
        assert!(ba.0.actors().iter().any(|a| a.key() == "enemy_9025_aclts"), "Friendly Note summon must spawn");
        assert!(ba.0.actors()[2].hp() < 50000.0, "Note summon must have attacked mob_50k at (2,5)");
        assert!(!ba.0.actors()[2].flag(simcore_engine::engine::Flag::Silence), "3_07 must not leak Silence to unrelated enemy_-prefixed summons");
        assert!(ba.0.actors()[3].flag(simcore_engine::engine::Flag::Silence), "3_07 holder attack must still apply Silence");
    }
}
