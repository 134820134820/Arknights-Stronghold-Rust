use super::*;
use confinement::{Confinement, ConfinementState, ConfinementTurn, confined_mods, liberty_mods};
use refraction::refraction_changed;
use simcore_model::wave_content::{EnemyDef, enemy_for_spawn};

fn resolve(
    defs: &Value,
    overrides: &Value,
    spawn: &Value,
    full_content: bool,
) -> Result<EnemyDef, String> {
    enemy_for_spawn(defs, overrides, spawn, full_content, REGISTRY.read_ability)
}

#[test]
fn overrides_precede_spawn_modifiers() {
    let defs = json!({"a": {"key": "enemy_a", "hooks": [], "maxHp": 200, "atk": 20, "aspd": 90, "bat": 1}});
    let overrides = json!({"a": {"stats": {"hp": 300}}, "enemy_a": {"stats": {"maxHp": null, "hp": -5, "atk": "12", "aspd": 0, "bat": 0, "lpr": 2}}});
    let spawn = json!({"enemyKey": "a", "mods": {"hpMul": 1.08, "atkMul": 0.8, "defMul": 0, "resMul": -1, "aspdAdd": 5}});
    let resolved = resolve(&defs, &overrides, &spawn, true).unwrap();
    assert_eq!(resolved.key, "enemy_a");
    assert_eq!(resolved.max_hp, 1.08);
    assert_eq!(resolved.atk, 12.0 * 0.8);
    assert_eq!(resolved.def, 0.0);
    assert_eq!(resolved.aspd, 95.0);
    assert_eq!(resolved.bat, 0.1);
    assert_eq!(resolved.lpr, 2.0);
}

#[test]
fn refuses_active_hooks() {
    let defs = json!({"a": {"key": "enemy_a", "hooks": ["enemy_b"]}});
    let spawn = json!({"enemyKey": "a"});
    assert_eq!(
        resolve(&defs, &Value::Null, &spawn, true).unwrap_err(),
        "unsupported enemy hook enemy_b"
    );
    assert!(resolve(&defs, &Value::Null, &spawn, false).is_ok());
}

#[test]
fn registry_keeps_the_unhandled_hook_in_error_messages() {
    for (kind, expected) in [("hitCount", "extra"), ("unregistered", "about")] {
        let defs = json!({"a": {
            "key": "enemy_a",
            "hooks": ["about", "extra"],
            "ability": {"key": "about", "kind": kind},
        }});
        let spawn = json!({"enemyKey": "a"});
        assert_eq!(
            resolve(&defs, &Value::Null, &spawn, true).unwrap_err(),
            format!("unsupported enemy hook {expected}")
        );
        let fallback = resolve(&defs, &Value::Null, &spawn, false).unwrap();
        assert!(fallback.ability.is_none());
    }
}

#[test]
fn confinement_changes_before_damage_frame() {
    let defs = json!({"a": {"key": "enemy_a", "hooks": ["enemy_a"], "ability": {
        "key": "enemy_a", "kind": "confinement", "freeAll": true,
        "talent": {"confinement.times": 9, "confinement.attack_speed": -50, "liberty.atk": 0.5},
    }}});
    let patch = json!({"enemy_a": {"talents": {"bb": {"confinement.times": 2.5}}}});
    let resolved = resolve(&defs, &patch, &json!({"enemyKey": "a"}), true).unwrap();
    let Some(&ability) = resolved
        .ability
        .as_ref()
        .and_then(|a| a.config::<Confinement>())
    else {
        panic!("expected confinement")
    };
    assert!(ability.free_all);
    assert_eq!(
        confined_mods(ability),
        json!({"aspd": -50.0, "defFlat": 0.0})
    );
    assert_eq!(liberty_mods(ability)["atkPct"], 0.5);
    let mut state = ConfinementState::default();
    assert_eq!(state.before_attack(ability), ConfinementTurn::Unchanged);
    assert_eq!(state.before_attack(ability), ConfinementTurn::Warning);
    assert_eq!(state.before_attack(ability), ConfinementTurn::Liberate);
    assert!(state.liberate());
    assert!(!state.liberate());
    assert_eq!(state.before_attack(ability), ConfinementTurn::Unchanged);
}

#[test]
fn strike_stun_counts_only_unsilenced_attacks() {
    let defs = json!({"a": {"key": "enemy_a", "hooks": ["enemy_a"], "ability": {
        "key": "enemy_a", "kind": "strikeStun", "skill": {"spCost": 2, "bb": {"stun": 1}},
    }}});
    let patch = json!({"enemy_a": {"skills": [
        {"prefabKey": "stuncombat", "spCost": 2, "bb": {"stun": 3}},
        {"prefabKey": "stuncombat", "spCost": 1, "bb": {"stun": 2}}
    ]}});
    let enemy = resolve(&defs, &patch, &json!({"enemyKey": "a"}), true).unwrap();
    let Some(&ability) = enemy
        .ability
        .as_ref()
        .and_then(|a| a.config::<strike_stun::StrikeStun>())
    else {
        panic!("expected strike stun")
    };
    let mut attacks = 0.0;
    assert_eq!(
        strike_stun::after_attack(ability, &mut attacks, false),
        None
    );
    assert_eq!(strike_stun::after_attack(ability, &mut attacks, true), None);
    assert_eq!(
        strike_stun::after_attack(ability, &mut attacks, false),
        Some(2.0)
    );
}

#[test]
fn hit_and_tick_transitions_preserve_runtime_memory() {
    let mut refraction = None;
    assert_eq!(refraction_changed(&mut refraction, false), Some(true));
    assert_eq!(refraction_changed(&mut refraction, false), None);
    assert_eq!(refraction_changed(&mut refraction, true), Some(false));
    assert_eq!(refraction_changed(&mut refraction, false), Some(true));
}

#[test]
fn bombardier_uses_its_declared_child_override() {
    let defs = json!({"parent": { "key": "parent", "hooks": ["parent"],
        "ability": {"key": "parent", "kind": "dthrow", "childOverride": "Attack.enemy_key", "child": "standard"}}});
    let spawn = json!({"enemyKey": "parent"});
    let child = |overrides: &Value| {
        resolve(&defs, overrides, &spawn, true)
            .unwrap()
            .child_keys
            .into_iter()
            .next()
            .flatten()
    };
    assert_eq!(child(&Value::Null).as_deref(), Some("standard"));
    let unrelated = json!({"parent":{"talents":{"bbStr":{"DeadSpawn.enemy_key":"other"}}}});
    assert_eq!(child(&unrelated).as_deref(), Some("standard"));
    let overrides = json!({"parent":{"talents":{"bbStr":{"Attack.enemy_key":"elite", "DeadSpawn.enemy_key":"other"}}}});
    assert_eq!(child(&overrides).as_deref(), Some("elite"));
}
