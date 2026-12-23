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
fn strike_stun_gains_during_silence_and_spends_only_when_available() {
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
    assert_eq!((ability.cost, ability.duration), (1., 2.));
    let mut charge = skill_sp::ChargedStrike::default();
    for (silenced, stuns) in [
        (true, false),
        (true, false),
        (false, true),
        (false, false),
        (false, true),
    ] {
        charge.select(ability.cost, silenced);
        assert_eq!(charge.resolve(ability.cost), stuns);
    }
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

// A kit that cannot work without a blackboard value refuses the enemy when the value is missing, rather than
// reading zero: 泥岩's charge, the 直击 guard's shell count and scale, the 收割者's summon count.
#[test]
fn kits_refuse_enemies_missing_a_required_blackboard_value() {
    let read = |key: &str, record: Value| {
        (REGISTRY.read_ability)(key, &record, &Value::Null, &Value::Null).is_some()
    };
    let mdrock = |talent: Value| json!({"kind": "mdrock", "skills": [], "talent": talent});
    assert!(read(
        "enemy_1511_mdrock",
        mdrock(json!({"charge.attack@enemy_mdrock_s_1[charge].atk": 0.6}))
    ));
    assert!(!read("enemy_1511_mdrock", mdrock(json!({}))));
    let guard = |bb: Value| json!({"kind": "cross_bomb", "skills": [{"prefabKey": "CrossBomb", "bb": bb}], "talent": {}});
    assert!(read(
        "enemy_1409_bdguad_2",
        guard(json!({"times": 2, "atk_scale": 0.4}))
    ));
    assert!(!read(
        "enemy_1409_bdguad_2",
        guard(json!({"atk_scale": 0.4}))
    ));
    let harchn = |bb: Value| json!({"kind": "harchn", "skills": [{"prefabKey": "SummonToken", "bb": bb}], "talent": {}});
    assert!(read("enemy_1133_harchn", harchn(json!({"cnt": 1}))));
    assert!(!read("enemy_1133_harchn", harchn(json!({}))));
}

#[test]
fn an_enhanced_strike_must_be_selected_again_after_resolution() {
    let mut charge = skill_sp::ChargedStrike::default();
    for _ in 0..2 {
        charge.select(2., false);
        assert!(!charge.resolve(2.));
    }
    charge.select(2., false);
    assert!(charge.resolve(2.));
    // A strike without a new selection cannot spend the previous skill again.
    assert!(!charge.resolve(2.));
    charge.select(2., false);
    assert!(!charge.resolve(2.));
    charge.select(2., false);
    assert!(charge.resolve(2.));
}

#[test]
fn native_enemy_ability_requires_a_matching_key_and_full_content() {
    let flower = "enemy_10003_trwlpl_2";
    for (key, full, expected) in [
        (flower, true, true),
        (flower, false, false),
        ("enemy_1007_slime", true, false),
        ("wolfLord", true, false),
    ] {
        let defs = json!({(key):{"key":key,"hooks":[],"ability":null}});
        let spawn = json!({"enemyKey":key});
        assert_eq!(
            resolve(&defs, &Value::Null, &spawn, full)
                .unwrap()
                .ability
                .is_some(),
            expected,
            "{key}"
        );
    }
}
