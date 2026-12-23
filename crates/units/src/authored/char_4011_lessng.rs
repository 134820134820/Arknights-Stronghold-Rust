use super::*;
use serde_json::json;
use simcore_engine::engine::{Buff, DamageEvent, Flag, SkillActivation, hooks::Hooks};
use std::rc::Rc;

const S1: &str = "skchr_lessng_1";
const S2: &str = "skchr_lessng_2";
const S3: &str = "skchr_lessng_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const DUEL: &str = "skill:lessng:duel";
const OATH: &str = "skill:lessng:oath";
const PAIN: &str = "talent:lessng:pain";
const REBORN: &str = "trait:lessng:reborn";

#[derive(Clone, Copy, Debug)]
struct Lessing {
    damage_cut: f64,
    duel_cut_scale: f64,
    duel_atk: f64,
    pain_atk: f64,
    pain_duration: f64,
    block_scale: f64,
    oath_block_scale: f64,
    oath_hp: f64,
    oath_self_damage: f64,
    block_penetration: f64,
    rebirth: Option<Rebirth>,
}

#[derive(Clone, Copy, Debug)]
struct Rebirth {
    hp_mul: f64,
    aspd: f64,
    hp_ratio: f64,
}

#[derive(Debug)]
struct RebornAt(u32);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let talent = &d["namedTalents"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S2 => {
            skill.kind = SkillKind::Passive;
            // S2 uses its own attack mode only while the duel buff lasts, even though the passive stays active.
            unit.skill_attack_mode = Some(|a| a.buffs().iter().any(|buff| buff.key == DUEL));
        }
        _ => {}
    }
    let rebirth = (!tb["hp_ratio"].is_null()
        && (!tb["max_hp"].is_null() || !tb["value"].is_null()))
    .then(|| Rebirth {
        hp_mul: n(tb, "max_hp", 1. - n(tb, "value", 0.6)).max(0.05),
        aspd: n(tb, "attack_speed", 0.),
        hp_ratio: n(tb, "hp_ratio", 1.),
    });
    unit.kit_config = Some(Rc::new(Lessing {
        damage_cut: n(&talent[0]["bb"], "damage_resistance", 0.),
        duel_cut_scale: n(bb, "talent_scale", 1.),
        duel_atk: n(bb, "atk", 0.),
        pain_atk: n(&talent[1]["bb"], "atk", 0.),
        pain_duration: n(&talent[1]["bb"], "add_atk_duration", 15.),
        block_scale: n(tb, "atk_scale", 1.),
        oath_block_scale: n(bb, "lessng_s3[atk_scale].atk_scale", 1.),
        oath_hp: n(bb, "max_hp", 0.),
        oath_self_damage: n(bb, "magical_value", 0.),
        block_penetration: n(&d["moduleTalents"], "def_penetrate", 0.),
        rebirth,
    }));
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Lessing>().copied() else {
            return;
        };
        if skill.id == S2 && skill.duration > 0. {
            let mut buff = Buff::new(DUEL, json!({"atkPct": c.duel_atk}));
            buff.left = skill.duration;
            b.actor_mut(i).put(buff);
        } else if skill.id == S3 {
            if lumen::ABNORMAL
                .iter()
                .any(|key| b.actors()[i].has_catalogue_status(key))
            {
                // S3 deals this damage to him before it cleanses him or raises his max HP.
                let mut hit = DamageEvent::new(Some(i), DamageType::Arts, c.oath_self_damage);
                hit.can_dodge = false;
                hit.is_skill = true;
                hit.tags = vec!["skill", "lessngOath"];
                b.deal_damage(i, hit);
                if !b.actors()[i].alive {
                    return;
                }
                lumen::cleanse(b, i);
            }
            b.actor_mut(i)
                .put(Buff::new(OATH, json!({"hpPct": c.oath_hp})));
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Lessing>().is_some() {
            b.actor_mut(i).remove(OATH);
        }
    });
    h.on_before_attack.on(0, false, |b, i, _, _, profile| {
        let a = &b.actors()[i];
        if a.unit_config::<Lessing>().is_none() {
            return;
        }
        if a.buffs().iter().any(|buff| buff.key == DUEL) {
            profile.hits = 2; // S2 hits twice
        }
        if a.flag(Flag::Silence) && a.skill_definition().is_some_and(|k| k.id == S3) {
            b.activate_ready_skill(i, SkillActivation::IgnoreSilence);
        }
    });
    h.on_before_status.on(0, false, |b, _, i, event| {
        if lumen::ABNORMAL.contains(&event.status.key())
            && b.actors()[i].buffs().iter().any(|buff| buff.key == OATH)
        {
            event.cancel = true;
        }
    });
    h.on_damage_hit.on(0, false, |b, target, hit| {
        let a = &b.actors()[target];
        if let Some(c) = a.unit_config::<Lessing>().copied().filter(|_| !a.hidden) {
            if c.damage_cut > 0.
                && matches!(hit.kind, DamageType::Phys | DamageType::Arts)
                && a.blocked_enemies()
                    .iter()
                    .any(|&j| b.actors()[j].alive && b.actors()[j].blocker() == Some(target))
                && hit
                    .source
                    .is_none_or(|j| b.actors()[j].blocker() != Some(target))
            {
                let scale = if a.buffs().iter().any(|buff| buff.key == DUEL) {
                    c.duel_cut_scale
                } else {
                    1.
                };
                hit.multiplier *= (1. - c.damage_cut * scale).max(0.);
            }
            if c.pain_atk != 0. {
                let mut buff = Buff::new(PAIN, json!({"atkPct": c.pain_atk}));
                buff.left = c.pain_duration;
                b.actor_mut(target).put(buff);
            }
        }
        let Some(source) = hit.source.filter(|_| b.actors()[target].is_enemy()) else {
            return;
        };
        let a = &b.actors()[source];
        if let Some(c) = a.unit_config::<Lessing>()
            && let Some(blocker) = b.actors()[target].blocker()
        {
            if hit.is_attack {
                let scale = if a.buffs().iter().any(|buff| buff.key == OATH) {
                    c.oath_block_scale
                } else {
                    1.
                };
                hit.amount *= c.block_scale * scale;
            }
            if blocker == source {
                hit.def_ignore_pct += c.block_penetration;
            }
        }
    });
    h.on_fatal.on(-60, false, |b, i, _, _, prevented| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lessing>().and_then(|c| c.rebirth) else {
            return;
        };
        let seq = a.deployment();
        if *prevented
            || a.flag(Flag::Undying)
            || a.content()
                .get::<RebornAt>()
                .is_some_and(|used| used.0 == seq)
        {
            return;
        }
        *prevented = true;
        let a = b.actor_mut(i);
        a.content_mut().insert(RebornAt(seq));
        a.put(Buff::new(
            REBORN,
            json!({"hpMul": c.hp_mul, "aspd": c.aspd}),
        ));
        a.set_current_hp((a.max_hp() * c.hp_ratio).max(1.));
    });
}
