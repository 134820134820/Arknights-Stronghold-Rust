//! Tests share one immutable release; each battle is built independently.
use serde_json::Value;
#[path = "support/attack_field.rs"]
mod attack_field;
mod support;

fn base_spec() -> Value {
    serde_json::from_str::<Value>(include_str!("fixtures/crate.json")).unwrap()["spec"].take()
}

fn resolve(spec: &Value) -> Value {
    let mut data = support::pack().resolve(spec).expect("resolve field");
    data["effect"] = support::pack().effects().clone();
    data
}

fn apply_unit(spec: &mut Value, patch: Value) {
    if let Some(fields) = patch.as_object() {
        spec["players"][0]["units"][0]
            .as_object_mut()
            .unwrap()
            .extend(fields.clone());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn release_loads_every_mode_and_rejects_unknowns() {
    let season = support::season();
    let modes = season.raw()["config"]["modes"].as_object().unwrap();
    assert!(modes.contains_key("mode_single_20"));
    for id in modes.keys() {
        assert_eq!(season.modes.get(id).unwrap().mode_id(), id);
    }
    assert!(season.modes.get("mode_not_in_season").is_err());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reject_mixed_releases_and_missing_content() {
    use simcore::engine::Battle;
    let pack = support::pack();
    let mut spec = base_spec();
    spec["version"] = "unexpected".into();
    assert!(
        Battle::prepare(&spec, pack)
            .err()
            .unwrap()
            .contains("version")
    );
    let mut spec = base_spec();
    spec["spawns"][0]["enemyKey"] = "unknown_enemy".into();
    assert!(
        Battle::prepare(&spec, pack)
            .err()
            .unwrap()
            .contains("unknown_enemy")
    );
    let mut spec = base_spec();
    spec["players"][0]["units"][0]["chessId"] = "unknown_unit".into();
    assert!(
        Battle::prepare(&spec, pack)
            .err()
            .unwrap()
            .contains("unknown_unit")
    );
    let spec = base_spec();
    let mut data = resolve(&spec);
    data["unit"]["units"][0][0]["definition"]["kitKey"] = "unknown_kit".into();
    let reason = support::build(&spec, &data)
        .err()
        .expect("missing skill must fail");
    assert!(reason.contains("kit"), "{reason}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn default_units_and_explicit_diy_choices_resolve_full_skills() {
    let season = support::season();
    for (id, chess) in season.raw()["chess"].as_object().unwrap() {
        let mut input = serde_json::json!({"chessId":id});
        if chess["isDiy"] == true {
            // DIY is a slot the player fills. Test one explicit selection in every slot.
            assert!(season.pack.chess_row(&input).is_err(), "{id}");
            input["diy"] = serde_json::json!({"charId":"char_4152_morphs","skillIndex":0});
        }
        season
            .pack
            .chess_row(&input)
            .and_then(|row| simcore_units::load(&row.record(), "full"))
            .unwrap_or_else(|e| panic!("{id}: {e}"));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn season_wave_and_branch_enemies_have_supported_hooks() {
    use simcore::engine::Battle;
    let season = support::season();
    let mut spec = base_spec();
    for (id, wave) in season.raw()["waves"].as_object().unwrap() {
        // Validate each definition and its real overrides. Geometry and spawn timing are separate tests.
        let branches = season.pack.boss_branches(id)
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flat_map(|m| m.values())
            .flat_map(simcore_season::array)
            .flat_map(simcore_season::array);
        let keys = simcore_season::array(&wave["spawns"])
            .iter()
            .filter(|spawn| spawn["action"] != "ACTIVATE_PREDEFINED")
            .map(|spawn| spawn["key"].as_str().unwrap())
            .chain(branches.filter_map(|spawn| spawn["enemyKey"].as_str()))
            .collect::<std::collections::BTreeSet<_>>();
        assert!(!keys.is_empty(), "{id}");
        spec["waveId"] = id.clone().into();
        spec["enemyOverrides"] = wave["overrides"].clone();
        spec["spawns"] = keys
            .into_iter()
            .map(|key| serde_json::json!({"time":1, "enemyKey":key, "count":1, "routeIndex":0}))
            .collect();
        Battle::prepare(&spec, &season.pack)
            .and_then(|field| field.build())
            .unwrap_or_else(|reason| panic!("{id}: {reason}"));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_unimplemented_enemy_hook_cannot_silently_become_a_generic_enemy() {
    // These enemies have special abilities that are not implemented, so `prepare` must reject them.
    let mut spec = base_spec();
    for id in [
        "enemy_2016_csphtm",
        "enemy_2017_csphts",
        "enemy_2123_dyjsww",
    ] {
        spec["spawns"][0]["enemyKey"] = id.into();
        let reason = simcore::engine::Battle::prepare(&spec, support::pack())
            .and_then(|field| field.build())
            .err()
            .expect("must report missing hook");
        assert!(
            reason.contains(&format!("unsupported enemy hook {id}")),
            "{reason}"
        );
    }
}

#[path = "support/cast_field.rs"]
mod cast_field;
#[path = "support/combat_events.rs"]
mod combat_events;
#[path = "support/damage_field.rs"]
mod damage_field;
#[path = "support/equipment_field.rs"]
mod equipment_field;
#[path = "support/healing_field.rs"]
mod healing_field;
#[path = "support/health_field.rs"]
mod health_field;
#[path = "support/operator_field.rs"]
mod operator_field;
#[path = "support/spell_field.rs"]
mod spell_field;
#[path = "support/summon_field.rs"]
mod summon_field;
#[path = "support/trait_field.rs"]
mod trait_field;

mod cases {
    mod action_counter;
    mod arcane;
    mod area_reach;
    mod attack_cycle;
    mod attack_mode_switch;
    mod attack_timing;
    mod attack_triggers;
    mod attack_windups;
    mod aura;
    mod aura_hold;
    mod aura_lifetime;
    mod autocast;
    mod band_map_effects;
    mod bond_deployment;
    mod bench_entry;
    mod blaze2_effects;
    mod block_assignment;
    mod boss_exit;
    mod boss_scenes;
    mod box_collision;
    mod cancelled_hits;
    mod candle_damage;
    mod cast_interruption;
    mod cast_trigger;
    mod cello_apoptosis;
    mod chain_healing;
    mod charge_up;
    mod cold_shield;
    mod collider_overlap;
    mod content_interfaces;
    mod control_during_attack;
    mod control_resistance;
    mod damage_stages;
    mod drone_attacks;
    mod drum_recovery;
    mod elemental_healing;
    mod entrance;
    mod unit_skills;
    mod unit_effects;
    mod unit_rest;
    mod enemy_ability_rules;
    mod enemy_attack_slots;
    mod enemy_mode_switch;
    mod enemy_talent_rules;
    mod fatal_hit_protection;
    mod freeling_lifetime;
    mod funnel_dispatch;
    mod bond_traits;
    mod garrison_grants;
    mod garrison_ranges;
    mod deferred_damage;
    mod displacement;
    mod equipment_bearer_only;
    mod evasion;
    mod fear_and_disarm;
    mod form_change;
    mod hit_rate;
    mod lethal_hit;
    mod ground_spread;
    mod halo_links;
    mod ground_steering;
    mod heal_priority;
    mod healing_equipment;
    mod healing_modifiers;
    mod healing_over_time;
    mod healing_spells;
    mod health_costs;
    mod health_thresholds;
    mod iberia_stacks;
    mod injury_healing;
    mod kill_credit;
    mod kit_clocks;
    mod landing_effects;
    mod leader_skills;
    mod leaders;
    mod lemuen_wanted;
    mod life_steal;
    mod loss_without_hit;
    mod low_health_modifiers;
    mod magazine_cycle;
    mod main_turns;
    mod manifold_copy;
    mod module_attacks;
    mod module_defense;
    mod module_support;
    mod module_thresholds;
    mod opening_deploy_order;
    mod opening_mode;
    mod operator_patients;
    mod pause_aura;
    mod periodic_refresh;
    mod movement_and_shields;
    mod summons_and_attacks;
    mod route_cursor;
    mod precision_ranged;
    mod projectile_closures;
    mod projectile_contact;
    mod pipe_and_string;
    mod projectile_source;
    mod bond_effects;
    mod rampage_tick;
    mod reborn_card;
    mod required_blackboard;
    mod roster_talent_bench;
    mod same_operator_effects;
    mod single_kits;
    mod skill_attack_events;
    mod skill_attack_state;
    mod skill_endings;
    mod skill_lifecycle;
    mod skill_points;
    mod skill_projectiles;
    mod skill_recovery;
    mod skill_strikes;
    mod equipment_activation;
    mod status_effects;
    mod aura_duration;
    mod attack_effects;
    mod strike_fatal;
    mod skills_morphs_drones;
    mod skills_demkni_horn;
    mod skills_haruka_qiubai;
    mod skills_rosmontis_zima;
    mod skill_timing;
    mod skills_clemence_mon3trs;
    mod skills_manifold_harold;
    mod skills_flametail_saga;
    mod skills_thumpys_catherines;
    mod skills_kazemaru_holiday;
    mod skills_mudrock_misery;
    mod skills_touch_yanyou;
    mod sourceless_damage;
    mod spell_release;
    mod spell_sequences;
    mod spell_target_lock;
    mod splash_and_barriers;
    mod status_interactions;
    mod strategy_seats;
    mod summon_recall;
    mod target_priority;
    mod thorn_sea;
    mod thrown_flights;
    mod twin_items;
    mod ursus_bleed_clock;
    mod ursus_deferred_loss;
    mod v3_active_range;
    mod v3_battle_traits;
    mod v3_clemnt;
    mod v3_enemy_events;
    mod v3_enemy_skills;
    mod v3_frame_timing;
    mod v3_headb2;
    mod v3_liesel_ebnhlz;
    mod v3_mdrock;
    mod v3_morphs;
    mod v3_msnip;
    mod v3_raid_rebuild;
    mod v3_regular_kits;
    mod v3_replacement_skills;
    mod v3_sargon;
    mod v3_self_bound;
    mod v3_skadi2;
    mod v3_skill_cast_state;
    mod v3_tocka;
    mod v3_treasure;
    mod v3_weightless;
    mod yan_effects;
    mod yan_rider;
}
