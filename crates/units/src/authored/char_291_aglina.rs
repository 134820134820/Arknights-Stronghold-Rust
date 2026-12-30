use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, MASS_LOSS, hooks::Hooks};

pub(super) const SKILLS: &[&str] = &["skchr_aglina_1", "skchr_aglina_2", "skchr_aglina_3"];

const WEIGHTLESS: &str = "aglina:weightless";

#[derive(Clone, Copy, Debug)]
struct Aglina {
    field_aspd: f64,
    part_time_hp: f64,
    module_sp: f64,
    weightless: bool,
    out: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let val = |key, default| n(bb, key, default);
    // mods() drops zero entries
    if val("atk", 0.0) != 0.0 {
        attack_bonus(skill, bb);
    }
    match skill.id.as_str() {
        "skchr_aglina_1" => {}
        "skchr_aglina_2" => {
            // A positive value below 1 is the new interval ratio, else flat seconds ÷ base attack interval.
            let v = val("base_attack_time", 0.0);
            let bat = n(&d["stats"], "bat", 1.0);
            let pct = if v > 0.0 && v < 1.0 {
                v - 1.0
            } else if v != 0.0 {
                (v / if bat != 0.0 { bat } else { 1.0 }).max(-0.9)
            } else {
                0.0
            };
            bat_layered(&d["skill"], &mut skill.mods, pct);
            skill.attack.enabled = true;
        }
        _ => {
            skill.range = grid(&raw["rangeGrid"]);
            skill.max_targets = Some(val("attack@max_target", 1.0).max(1.0) as usize);
            skill.attack.enabled = true;
        }
    }
    // trait: no normal attack while S2 / S3 is off
    if skill.id != "skchr_aglina_1" {
        unit.profile.no_attack_unless_skill = true;
    }
    unit.kit_config = Some(std::sync::Arc::new(Aglina {
        field_aspd: n(&d["namedTalents"][0]["bb"], "attack_speed", 0.0),
        part_time_hp: n(&d["namedTalents"][1]["bb"], "hp_recovery_per_sec", 0.0),
        module_sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.0),
        weightless: skill.id == "skchr_aglina_3",
        out: if skill.id == "skchr_aglina_2" { val("damage_scale", 1.0) } else { 1.0 },
    }));
    unit.install_owned_hooks = Some(install_auras);
    Ok(())
}

fn kit(b: &Battle, i: usize) -> Option<Aglina> {
    b.actors()[i].unit_config::<Aglina>().copied()
}

/// S3: every enemy on the field is weightless while the skill is on.
fn weightless(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let on = a.alive && a.active;
    let all = 0..b.actors().len();
    // Every 失重 is one effect, whoever gives it: any already on the enemy is the only one.
    b.lease_aura(
        all,
        WEIGHTLESS,
        Some(MASS_LOSS),
        Some(i),
        |b, j| on && b.actors()[j].is_enemy() && b.actors()[j].alive,
        || {
            let mut buff = Buff::new_status(WEIGHTLESS, json!({"massFlat": -1}));
            buff.source = Some(i);
            buff
        },
    );
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, _| {
        if kit(b, i).is_some_and(|k| k.weightless) {
            weightless(b, i);
        }
    });
}

fn install_auras(b: &mut Battle, i: usize) {
    let k = kit(b, i).unwrap();
    if k.out != 1.0 {
        b.hooks_mut().on_damage_output.from_unit(i, 0, false, move |b, i, _, _, damage| {
            if b.actors()[i].active {
                *damage *= k.out;
            }
        });
    }
    if k.weightless {
        b.hold_aura_on(i, Watch::ANYONE, move |b| weightless(b, i));
    }
    // talents install in order (加速力场, 兼职工作), then the kit's module aura.
    if k.field_aspd != 0.0 {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].alive;
            let targets = b.aura_allies(i, "aglina:field", on, |_, _| true);
            b.lease_on(&targets, "aglina:field", i, k.field_aspd, || json!({"aspd":k.field_aspd}));
        });
    }
    // an HP-regeneration attribute: 禁疗 does not stop it
    if k.part_time_hp > 0.0 {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].alive && !b.actors()[i].active;
            let targets = b.aura_allies(i, "aglina:parttime", on, |_, _| true);
            b.lease_on(&targets, "aglina:parttime", i, k.part_time_hp, || {
                json!({"hpRegen":k.part_time_hp})
            });
        });
    }
    if k.module_sp > 0.0 {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].alive && b.range_has(i, false, 1);
            b.hold_stats(i, "aglina:module", on.then(|| [(Attr::SpRecoveryFlat, k.module_sp)]));
        });
    }
}
