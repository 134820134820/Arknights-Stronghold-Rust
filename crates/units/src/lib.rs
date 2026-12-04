use serde_json::Value;
use simcore_engine::unit_content::*;
use simcore_model::json::{blackboard as n, number as num};
mod authored;
pub mod layers;
mod professions;
use professions::attack_profile;

pub fn install(hooks: &mut simcore_engine::engine::hooks::Hooks) {
    professions::install(hooks);
    authored::install(hooks);
    hooks
        .install_unit
        .on(0, false, professions::install_trait_attack_speed);
}

fn yes(data: &Value, key: &str) -> bool {
    data[key].as_bool().unwrap_or(false)
}

fn string<'a>(data: &'a Value, key: &str, default: &'a str) -> &'a str {
    data[key].as_str().unwrap_or(default)
}

fn grid(value: &Value) -> Option<Range> {
    value
        .as_array()?
        .iter()
        .map(|cell| {
            Some([
                cell[0].as_i64()?.try_into().ok()?,
                cell[1].as_i64()?.try_into().ok()?,
            ])
        })
        .collect()
}

fn targetable_foe(a: &simcore_engine::engine::Actor) -> bool {
    a.is_selectable_foe()
}

fn push_mod(mods: &mut Mods, key: &str, value: f64) {
    mods.push((key.to_owned(), value));
}

fn status(status: Status, duration: f64) -> HitStatus {
    HitStatus { status, duration }
}

fn instant_kind(charges: usize) -> SkillKind {
    if charges > 1 {
        SkillKind::Charges
    } else {
        SkillKind::Instant
    }
}

fn bat_layered(skill: &Value, mods: &mut Mods, fallback: f64) {
    let bb = &skill["bb"];
    let v = num(&bb["base_attack_time"])
        .or_else(|| num(&bb["attack@base_attack_time"]))
        .or_else(|| num(&bb["skill@base_attack_time"]));
    match layers::layer_mod(skill, "base_attack_time", v) {
        Some((key, value)) => layers::merge_mod(mods, key, value),
        None => push_mod(mods, "batPct", fallback),
    }
}

fn bat_mod(change: f64, base: f64, interval_shorter: bool) -> f64 {
    if interval_shorter && change > 0.0 && change < 1.0 {
        change - 1.0
    } else {
        (change / base).max(-0.9)
    }
}

// content/kits/ops/op-chen2.js AMMO_SKILL, evaluated on the selected skill record.
fn uses_cartridges(description: &str) -> bool {
    description.match_indices("攻击装有").any(|(i, prefix)| {
        let tail = &description[i + prefix.len()..];
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        n > 0
            && ["发弹药", "发子弹"]
                .iter()
                .any(|suffix| tail[n..].starts_with(suffix))
    })
}

fn skill_definition(d: &Value) -> Result<SkillContent, String> {
    let trigger = &d["trigger"];
    let raw_rule = string(trigger, "rule", "DEFAULT");
    let rule = SkillTrigger::from_data(raw_rule)
        .or_else(|| (raw_rule == "MLYSS_WTRMAN").then_some(SkillTrigger::Default))
        .ok_or_else(|| format!("skill trigger {}", raw_rule.to_ascii_uppercase()))?;
    let sp_type = match string(d, "spType", "time") {
        "time" => SpType::Time,
        "attack" => SpType::Attack,
        "hurt" => SpType::Hurt,
        "none" => SpType::None,
        sp_type => return Err(format!("unit skill SP behavior {sp_type}")),
    };
    Ok(SkillContent {
        id: string(d, "id", "skill").to_owned(),
        kind: SkillKind::Instant,
        sp_type,
        rule,
        trigger_range: grid(&trigger["grid"]),
        trigger_conditions: trigger["conditions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                c.as_str()
                    .and_then(TriggerCondition::from_data)
                    .ok_or_else(|| format!("skill trigger condition {c}"))
            })
            .collect::<Result<_, _>>()?,
        trigger_skill_range: grid(&trigger["skillRangeGrid"]),
        trigger_custom_range: grid(&trigger["customRangeGrid"]),
        begin_anim: d["beginAnim"].as_f64().filter(|v| *v > 0.).unwrap_or(0.),
        requires_free_summon_tile: false,
        trigger_allies: yes(trigger, "allies"),
        ally_targets: None,
        trigger_heal: None,
        trigger_flying_in_skill_range: false,
        range: None,
        range_extend: None,
        no_range_extend: false,
        target_priority: None,
        max_targets: None,
        duration: n(d, "duration", 0.0).max(0.0),
        cost: n(d, "spCost", 0.0).max(0.0),
        init_sp: n(d, "initSp", 0.0).max(0.0),
        charges: n(d, "maxCharges", 1.0).max(1.0) as usize,
        ammo: 0,
        uses_cartridges: uses_cartridges(string(d, "description", "")),
        manual: string(d, "skillType", "MANUAL") == "MANUAL",
        activate_on_deploy: false,
        no_heal: false,
        no_events: false,
        mods: Vec::new(),
        attack: SkillAttack::default(),
        start: Vec::new(),
        attack_allies_and_ignore_abnormal: false,
        release_funnel: None,
        periodic_damage_to_bound: None,
    })
}

fn attack_windup(v: &Value) -> Option<std::rc::Rc<AttackWindup>> {
    use simcore_model::wave_content::attack_timing_record as record;
    if !v.is_object() {
        return None;
    }
    let skills = v["skills"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, r)| (id.clone(), record(r)))
        .collect();
    Some(std::rc::Rc::new(AttackWindup {
        default: record(&v["default"]),
        skills,
    }))
}

pub fn from_data(record: &Value, mode: &str) -> Result<UnitContent, String> {
    let d = &record["definition"];
    let id = d["id"]
        .as_str()
        .ok_or("unit definition missing")?
        .to_owned();
    if mode == "full"
        && d["charId"] == "char_4152_morphs"
        && (d["kitKey"] != "char_4152_morphs"
            || !record["summons"]["token_10073_morphs_ghost"].is_object())
    {
        let skill = string(&d["skill"], "id", "<missing>");
        return Err(format!(
            "unsupported battle kit char_4152_morphs skill {skill} in {id}: Carlton behavior is unavailable"
        ));
    }
    let st = &d["stats"];
    let stat = |key: &str| n(st, key, f64::NAN);
    let stats = UnitStats {
        max_hp: stat("maxHp"),
        atk: stat("atk"),
        def: stat("def"),
        res: stat("res"),
        aspd: stat("aspd"),
        bat: stat("bat"),
        block_count: stat("blockCnt"),
        cost: stat("cost"),
        respawn_time: stat("respawnTime"),
        sp_recovery: stat("spRecovery"),
        taunt: stat("tauntLevel"),
        mass: stat("massLevel"),
        hp_regen: stat("hpRecoveryPerSec"),
    };
    if [
        "maxHp",
        "atk",
        "def",
        "res",
        "aspd",
        "bat",
        "blockCnt",
        "cost",
        "respawnTime",
        "spRecovery",
        "tauntLevel",
        "massLevel",
        "hpRecoveryPerSec",
    ]
    .iter()
    .any(|key| !stat(key).is_finite())
    {
        return Err(format!("unit stats missing for {id}"));
    }
    let trait_attack_speed = professions::trait_attack_speed(d, &id)?;
    let mut out = UnitContent {
        id,
        character_id: string(d, "charId", "").to_owned(),
        deployment_position: d["position"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(|p| match p {
                "MELEE" => DeploymentPosition::Melee,
                "RANGED" => DeploymentPosition::Ranged,
                "ALL" => DeploymentPosition::Either,
                _ => DeploymentPosition::Other,
            }),
        tier: n(d, "tier", 1.0).floor().max(1.0) as u32,
        profession: string(d, "profession", "WARRIOR").into(),
        nation: string(d, "nation", "").into(),
        student: authored::is_student(string(d, "charId", "")),
        stats,
        range: grid(&d["rangeGrid"]).ok_or("unit range missing")?,
        profile: attack_profile(d, mode)?,
        skill: None,
        talents: Vec::new(),
        kit_config: None,
        init_actor_state: None,
        install_owned_hooks: None,
        attack_condition: None,
        attack_hit_count: None,
        store_energy: None,
        initial_token_flags: Default::default(),
        uses_ground_path_tiles: false,
        terrain_immune: false,
        elemental_hit_immune: false,
        board_token: None,
        trait_attack_speed,
        sp_recovery_condition: None,
        cultivate_atk: n(&record["cultivate"], "atk", 1.0),
        cultivate_def: n(&record["cultivate"], "def", 1.0),
        cultivate_hp: n(&record["cultivate"], "hp", 1.0),
        attack_windup: attack_windup(&d["attackWindup"]),
        immune: d["immune"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(StatusImmunity::from_data)
            .collect(),
    };
    professions::add_initial_talents(d, &mut out.talents);
    match mode {
        "map" if authored::kit(&out.id).is_some() => {
            let mut record = d.clone();
            record["kitKey"] = d["id"].clone();
            out.skill = Some(authored::load(&mut out, &record)?);
        }
        "none" => {}
        "full" if yes(d, "customKit") => return Err(format!("unit custom kit {}", out.id)),
        "full" if d["type"] == "token" => return Err(format!("unit token kit {}", out.id)),
        "full" if d["kitKey"].is_string() => {
            out.skill = Some(authored::load(&mut out, d)?);
        }
        "full" | "generic" | "map" => {
            out.skill = generic_skill(d)?;
            if yes(d, "otherBody") {
                if let Some(talents) = d["statTalents"].as_array() {
                    for (i, talent) in talents.iter().enumerate() {
                        if let Some(talent) = talent.as_object() {
                            out.talents.push(Talent::Permanent {
                                key: format!("talent:generic:{i}"),
                                mods: talent
                                    .iter()
                                    .filter_map(|(key, v)| Some((key.clone(), num(v)?)))
                                    .collect(),
                            });
                        }
                    }
                }
            }
        }
        _ => return Err(format!("unit content mode {mode}")),
    }
    Ok(out)
}

fn generic_skill(d: &Value) -> Result<Option<SkillContent>, String> {
    let raw = &d["skill"];
    if raw.is_null() {
        return Ok(None);
    }
    let mut sk = skill_definition(raw)?;
    let facts = &d["skillText"];
    let bb = &raw["bb"];
    let dp = (sk.id.split('[').next() == Some("skcom_charge_cost"))
        .then(|| num(&bb["cost"]).filter(|cost| *cost > 0.))
        .flatten();
    if yes(facts, "genericRuntime") && dp.is_none() {
        return Err(format!("unit generic skill callbacks {}", sk.id));
    }
    sk.kind = match string(facts, "genericKind", "") {
        "passive" => SkillKind::Passive,
        "duration" => SkillKind::Duration,
        "instant" => SkillKind::Instant,
        "charges" => SkillKind::Charges,
        "ammo" => SkillKind::Ammo,
        "toggle" => SkillKind::Toggle,
        other => return Err(format!("unit generic skill kind {other}")),
    };
    if let Some(dp) = dp {
        sk.rule = SkillTrigger::SpFull;
        sk.start.push(SkillStart::Dp(dp));
    }
    let plain = |key: &str| {
        num(&bb[key])
            .or_else(|| num(&bb[format!("attack@{key}")]))
            .or_else(|| num(&bb[format!("skill@{key}")]))
    };
    let attack = |key: &str| {
        num(&bb[format!("attack@{key}")])
            .or_else(|| num(&bb[key]))
            .or_else(|| num(&bb[format!("skill@{key}")]))
    };
    for (key, value) in layers::fixed_layer_mods(raw) {
        layers::merge_mod(&mut sk.mods, key, value);
    }
    let layered = |mods: &mut Mods, key: &str| match layers::layer_mod(raw, key, plain(key)) {
        Some((m, v)) => {
            if v != 0.0 || m.ends_with("Mul") {
                layers::merge_mod(mods, m, v);
            }
            true
        }
        None => false,
    };
    for (key, pct, flat) in [
        ("atk", "atkPct", "atkFlat"),
        ("def", "defPct", "defFlat"),
        ("max_hp", "hpPct", "hpFlat"),
    ] {
        if layered(&mut sk.mods, key) {
            continue;
        }
        if let Some(v) = plain(key).filter(|v| *v != 0.0) {
            push_mod(&mut sk.mods, if v.abs() > 5.0 { flat } else { pct }, v);
        }
    }
    for (key, map) in [
        ("attack_speed", "aspd"),
        ("block_cnt", "blockCnt"),
        ("taunt_level", "taunt"),
        ("sp_recovery_per_sec", "spRecoveryFlat"),
        ("magic_resist_penetrate_fixed", "resIgnoreFlat"),
        ("def_penetrate_fixed", "defIgnoreFlat"),
    ] {
        if matches!(key, "attack_speed" | "block_cnt") && layered(&mut sk.mods, key) {
            continue;
        }
        if let Some(value) = plain(key).filter(|v| *v != 0.0) {
            push_mod(&mut sk.mods, map, value);
        }
    }
    for (key, map) in [
        ("hp_recovery_per_sec", "hpRegen"),
        ("hp_recovery_per_sec_by_max_hp_ratio", "hpRegenRatio"),
        ("damage_scale", "dmgDealtMul"),
    ] {
        if let Some(value) = plain(key).filter(|v| *v > 0.0) {
            push_mod(&mut sk.mods, map, value);
        }
    }
    if layered(&mut sk.mods, "base_attack_time") {
    } else if let Some(value) = plain("base_attack_time").filter(|v| *v != 0.0) {
        push_mod(&mut sk.mods, "batPct", bat_mod(value, 1.0, false));
    }
    if plain("magic_resistance").is_some_and(|v| v != 0.0)
        && layered(&mut sk.mods, "magic_resistance")
    {
    } else if let Some(res) = plain("magic_resistance").filter(|v| *v != 0.0) {
        if res.abs() < 1.0 {
            push_mod(&mut sk.mods, "resMul", (1.0 + res).max(0.0));
        } else {
            push_mod(&mut sk.mods, "resFlat", res);
        }
    }
    if let Some(resist) = plain("damage_resistance").filter(|v| *v > 0.0 && *v < 1.0) {
        push_mod(&mut sk.mods, "dmgTakenMul", 1.0 - resist);
    }
    if yes(facts, "genericTimedDeployment") {
        sk.timed_at_deployment(n(facts, "genericDuration", 0.0));
        if yes(facts, "genericArts") {
            sk.attack.damage = Some(DamageType::Arts);
        }
    } else if sk.kind == SkillKind::Passive {
        sk.cost = 0.0;
    } else {
        sk.max_targets = attack("max_target")
            .filter(|v| *v > 0.0)
            .map(|v| v as usize);
        sk.range_extend = plain("ability_range_forward_extend")
            .filter(|v| *v > 0.0)
            .map(|v| v.round() as i32);
        sk.range = grid(&raw["rangeGrid"]).filter(|v| !v.is_empty());
        sk.attack.attack_scale = if yes(facts, "genericIgnoreAttackScale") {
            None
        } else {
            num(&bb["attack@atk_scale"])
                .or_else(|| num(&bb["atk_scale"]))
                .or_else(|| num(&bb["skill@atk_scale"]))
                .filter(|v| *v > 0.0)
        };
        sk.attack.heal_scale = attack("heal_scale").filter(|v| *v > 0.0);
        sk.attack.hits = attack("times")
            .filter(|v| *v > 1.0)
            .map(|v| v.min(10.0) as usize);
        sk.attack.splash_radius = num(&bb["attack@range_radius"]).filter(|v| *v > 0.0 && *v < 5.0);
        sk.attack.no_attack = sk.kind == SkillKind::Duration && yes(facts, "genericStopAttack");
        if sk.kind == SkillKind::Ammo {
            sk.ammo = plain("trigger_time")
                .or_else(|| plain("ammo"))
                .or_else(|| plain("cnt"))
                .unwrap_or(8.0)
                .max(1.0) as usize;
        }
        if matches!(sk.kind, SkillKind::Instant | SkillKind::Charges)
            && (!sk.mods.is_empty()
                || sk.range.is_some()
                || sk.max_targets.is_some()
                || sk.range_extend.is_some())
        {
            sk.attack.enabled = true;
        }
    }
    sk.attack.enabled |= sk.attack.attack_scale.is_some()
        || sk.attack.heal_scale.is_some()
        || sk.attack.hits.is_some()
        || sk.attack.splash_radius.is_some()
        || sk.attack.no_attack
        || sk.attack.damage.is_some();
    Ok(Some(sk))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn morphs_diy_does_not_fall_back_to_generic_in_full_battle_content() {
        let mut record = json!({
            "definition": {
                "id": "chess_char_5_diy1_a", "charId": "char_4152_morphs",
                "diyFor": "chess_char_5_diy1_a", "kitKey": null, "customKit": false,
                "profession": "CASTER", "subProf": "soulcaster",
                "stats": {"maxHp": 100, "atk": 10, "def": 20, "res": 0, "aspd": 100,
                    "bat": 1.6, "blockCnt": 1, "cost": 20, "respawnTime": 66,
                    "spRecovery": 1, "tauntLevel": 0, "massLevel": 0, "hpRecoveryPerSec": 0},
                "rangeGrid": [[0, 0]], "skill": {}
            }
        });
        for skill in ["skchr_morphs_1", "skchr_morphs_2", "skchr_morphs_3"] {
            record["definition"]["skill"]["id"] = json!(skill);
            let error = from_data(&record, "full").unwrap_err();
            assert!(error.contains(&format!(
                "unsupported battle kit char_4152_morphs skill {skill}"
            )));
            assert!(error.contains("chess_char_5_diy1_a"));
        }
    }

    #[test]
    fn authored_kit_uses_resolved_key_and_selected_skill() {
        let mut record = json!({
            "definition": {
                "id": "chess_char_1_02_a", "kitKey": "chess_char_1_12_a",
                "profession": "WARRIOR", "subProf": "centurion",
                "stats": {"maxHp": 100, "atk": 10, "def": 20, "res": 0, "aspd": 100,
                    "bat": 1, "blockCnt": 2, "cost": 10, "respawnTime": 60,
                    "spRecovery": 1, "tauntLevel": 0, "massLevel": 0, "hpRecoveryPerSec": 0},
                "rangeGrid": [[0, 0], [0, 1]],
                "skill": {"id": "skcom_atk_up[2]", "duration": 25, "bb": {"atk": 0.35}},
                "namedTalents": [{"bb": {"hp_ratio": 0.09}, "rangeGrid": [[0, 0]]}]
            },
            "cultivate": {"atk": 1.1, "def": 1.1, "hp": 1.1}
        });
        let unit = from_data(&record, "full").unwrap();
        assert_eq!(unit.stats.atk, 10.0);
        assert_eq!(unit.cultivate_atk, 1.1);
        assert!(unit.profile.hit_all_blocked);
        let skill = unit.skill.unwrap();
        assert_eq!(skill.kind, SkillKind::Duration);
        assert_eq!(skill.mods, [("atkPct".into(), 0.35)]);
        assert!(!skill.no_heal);
        assert!(matches!(
            unit.talents[0],
            Talent::HealNearbyDeath { ratio: 0.09, .. }
        ));

        record["definition"]["traitSpeedRule"] = json!(true);
        assert!(
            from_data(&record, "full")
                .unwrap_err()
                .contains("conditional attack speed")
        );
        record["definition"]["traitSpeedRule"] = json!(false);

        record["definition"]["skill"]["id"] = json!("skchr_yak_1");
        assert_eq!(
            from_data(&record, "full").unwrap_err(),
            "unit authored kit chess_char_1_02_a skill skchr_yak_1"
        );
        record["definition"]["skill"] = Value::Null;
        assert_eq!(
            from_data(&record, "full").unwrap_err(),
            "unit authored passive kit chess_char_1_02_a"
        );
    }

    #[test]
    fn v3_operator_skills_load_their_blackboard_from_resolved_definitions() {
        let mut record = json!({
            "definition": {
                "id": "chess_char_1_20_a", "kitKey": "char_4169_caledo",
                "profession": "TANK", "subProf": "primprotector",
                "stats": {"maxHp": 2454, "atk": 475, "def": 352, "res": 10, "aspd": 100,
                    "bat": 1.6, "blockCnt": 3, "cost": 21, "respawnTime": 66,
                    "spRecovery": 1, "tauntLevel": 0, "massLevel": 0, "hpRecoveryPerSec": 0},
                "rangeGrid": [[0, 0]],
                "skill": {"id": "skchr_caledo_2", "duration": 35, "bb": {
                    "atk": 0.7, "max_hp": 0.6, "damage_resistance": 0.3,
                    "attack@ep_damage_ratio": 0.25, "ep_damage_ratio": 0.15
                }},
                "namedTalents": [{"bb": {"hp_ratio_1": 0.02, "hp_ratio_2": 0.03}}]
            }
        });
        let unit = from_data(&record, "full").unwrap();
        assert!(unit.install_owned_hooks.is_some());
        let skill = unit.skill.unwrap();
        assert_eq!(skill.mods, [("atkPct".into(), 0.7), ("hpPct".into(), 0.6)]);
        assert!(skill.attack.enabled);
        assert_eq!(skill.attack.hit_all_blocked, Some(true));

        let d = &mut record["definition"];
        d["id"] = json!("chess_char_2_24_b");
        d["kitKey"] = json!("char_4078_bdhkgt");
        d["profession"] = json!("SNIPER");
        d["subProf"] = json!("aoesniper");
        d["skill"] = json!({"id": "skchr_bdhkgt_1", "duration": 30,
            "bb": {"atk": 0.55, "attack_speed": 20}});
        d["traitBb"] = json!({"def_penetrate_fixed": 100});
        d["namedTalents"] = json!([{"bb": {"runtime_cost": -3, "atk": 0.15}}]);
        let unit = from_data(&record, "full").unwrap();
        assert!(unit.install_owned_hooks.is_some());
        assert_eq!(unit.profile.splash_radius, 1.);
        assert_eq!(unit.profile.projectile.speed(), Some(12.));
        assert!(matches!(&unit.talents[0], Talent::Permanent { mods, .. }
            if mods == &[("defIgnoreFlat".into(), 100.)]));
        assert_eq!(
            unit.skill.unwrap().mods,
            [("atkPct".into(), 0.55), ("aspd".into(), 20.)]
        );
    }

    #[test]
    fn profession_config_preserves_character_override_and_mode_gates() {
        let mut splash = json!({"subProf": "splashcaster", "charId": "char_253_greyy"});
        assert_eq!(attack_profile(&splash, "none").unwrap().splash_radius, 1.0);
        splash["splashRadius"] = json!(1.2);
        assert_eq!(attack_profile(&splash, "none").unwrap().splash_radius, 1.2);

        let mut hunter = json!({"subProf": "hunter", "kitKey": "char_4117_ray"});
        assert!(attack_profile(&hunter, "full").is_ok());
        assert!(attack_profile(&hunter, "none").is_err());
        hunter["kitKey"] = json!("char_346_aosta");
        assert!(attack_profile(&hunter, "full").is_err());
    }

    #[test]
    fn skywalker_profile_supplies_its_initial_blocking_flag() {
        let profile = attack_profile(&json!({"subProf":"skywalker"}), "none").unwrap();
        assert!(matches!(
            profile.trait_behavior,
            Some(TraitBehavior::InitialFlag {
                key: "trait:skywalker",
                flag: "blockFly"
            })
        ));
    }

    #[test]
    fn condition_values_use_reference_thresholds() {
        let protect = Talent::ProtectAura {
            ratio: 0.7,
            resistance: 0.1,
        };
        assert!(protect.protect_aura(0.7).is_none());
        assert_eq!(
            protect.protect_aura(0.71).unwrap().1,
            [("physTakenMul".into(), 0.9), ("artsTakenMul".into(), 0.9),]
        );
        assert_eq!(
            Talent::nation_attack_multiplier(1.09, "minos", 0.75, 0.75),
            1.09
        );
        assert_eq!(
            Talent::nation_attack_multiplier(1.09, "minos", 0.76, 0.75),
            1.0
        );
    }
}
