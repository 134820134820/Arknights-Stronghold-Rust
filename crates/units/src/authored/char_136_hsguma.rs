use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, Flag, hooks::Hooks};
use std::rc::Rc;

const S1: &str = "skchr_hsguma_1";
const S2: &str = "skchr_hsguma_2";
const S3: &str = "skchr_hsguma_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const ARMOR: &str = "hsguma:armor";
const THORNS: &str = "hsguma:thorns";
const TANK_AURA: &str = "hsguma:def";
const MODULE: &str = "hsguma:module";
// tier4.js AURA and AURA_DUR.
const AURA_PERIOD: f64 = 0.2;
const AURA_DURATION: f64 = 0.25;
// skchr_hsguma_3 ChannelingMeleeAttack: first cut after _preDelay, then one every _triggerDelta.
const SAW_FIRST: f64 = 0.4;
const SAW_EVERY: f64 = 1.0;

#[derive(Debug, Default)]
struct Saw {
    elapsed: f64,
    next: f64,
}

#[derive(Clone, Copy, Debug)]
struct Hoshiguma {
    block: f64,
    tank_def: f64,
    module_def: f64,
    /// S2 荆棘: the counter's ATK scale, only when S2 is the selected skill.
    thorns: Option<f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match skill.id.as_str() {
        S1 => {
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        }
        S2 => {
            skill.kind = SkillKind::Passive;
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
        }
        S3 => {
            // skchr_hsguma_3 "对前方一格的所有敌人使用盾牌进行切割": the skill's ability is a
            // ChannelingMeleeAttack (_triggerDelta 1, _preDelay 0.4, _atkScale 1, physical) whose
            // BlockedOrAdvancedSelector takes every ground enemy (_targetMotion 1, _limitTargetNum 0) in her box range;
            // the normal attack does not run meanwhile.
            attack_bonus(skill, bb);
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
            skill.attack.enabled = true;
            skill.attack.no_attack = true;
        }
        _ => return Err(format!("unsupported Hoshiguma skill {}", skill.id)),
    }
    // tier4.js tbb(def, i) reads def.talents[i].bb; the module's trait blackboard is def.traitBb.
    unit.kit_config = Some(Rc::new(Hoshiguma {
        block: n(&d["talents"][0]["bb"], "prob", 0.25),
        tank_def: n(&d["talents"][1]["bb"], "def", 0.06),
        module_def: n(&d["traitBb"], "def", 0.),
        thorns: (skill.id == S2).then(|| n(bb, "atk_scale", 0.65)),
    }));
    unit.install_owned_hooks = Some(install_hoshiguma);
    Ok(())
}

fn install_injury(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Hoshiguma>().copied() else {
        return;
    };
    if !a.buffs().iter().any(|buff| buff.key == ARMOR) {
        // PRTS 星熊: unqualified damage block, including true damage; HP loss skips injury effects.
        let mut armor = Buff::new(ARMOR, Value::Null);
        armor.persist = true;
        armor.injury.block_probability = c.block;
        b.actor_mut(i).put(armor);
    }
    if c.thorns.is_some() && !b.actors()[i].buffs().iter().any(|buff| buff.key == THORNS) {
        // PRTS 伤判效果: inverse damage still observes an instance cancelled by dodge/block.
        let mut thorns = Buff::new(THORNS, Value::Null);
        thorns.persist = true;
        thorns.injury.observe = Some(counter);
        b.actor_mut(i).put(thorns);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, false, |b| {
        for i in 0..b.operator_count() {
            install_injury(b, i);
        }
    });
    h.install_unit.on(0, false, install_injury);
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == S3 && b.actors()[i].unit_config::<Hoshiguma>().is_some() {
            *b.actor_mut(i).content_mut().get_or_default::<Saw>() = Saw {
                elapsed: 0.,
                next: SAW_FIRST,
            };
        }
    });
    h.on_skill_tick.on_kit::<Hoshiguma>(|b, i, k| {
        if k.id != S3 {
            return;
        }
        let a = b.actor_mut(i);
        // A stun or freeze interrupts the channel; the cut clock keeps running.
        let ready = a.can_act() && !a.flag(Flag::Sleep);
        let Some(saw) = a.content_mut().get_mut::<Saw>() else {
            return;
        };
        saw.elapsed += DT;
        if saw.elapsed + 1e-9 < saw.next {
            return;
        }
        saw.next += SAW_EVERY;
        if !ready {
            return;
        }
        let atk = b.actors()[i].attack();
        for j in b.attack_range_candidates(i) {
            let t = &b.actors()[j];
            if t.alive && !t.is_flying() {
                let mut cut = DamageEvent::new(Some(i), DamageType::Phys, atk);
                cut.is_skill = true;
                cut.tags.push("skill");
                b.deal_damage(j, cut);
            }
        }
    });
}

// tier1.js byEnemyDamage: an enemy source, not source-less, not an element gauge hit, not HP loss.
fn counter(b: &mut Battle, i: usize, _: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let a = &b.actors()[i];
    let Some(scale) = a.unit_config::<Hoshiguma>().and_then(|c| c.thorns) else {
        return;
    };
    let Some(j) = hit.source else { return };
    if !a.alive
        || !b.actors()[j].is_enemy()
        || !b.actors()[j].alive
        || hit.kind == DamageType::Element
        || hit.tags.contains(&"hpLoss")
    {
        return;
    }
    let mut thorn = DamageEvent::new(Some(i), DamageType::Phys, a.s.atk * scale);
    thorn.can_dodge = false;
    thorn.ignore_select = true;
    thorn.is_skill = true;
    thorn.tags = vec!["counter"];
    b.deal_damage(j, thorn);
}

fn install_hoshiguma(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Hoshiguma>().unwrap();
    // Talent 特种作战策略: the player's 重装 allies DEF +6 %.
    let tank_def = c.tank_def;
    b.every_owned_effect(i, AURA_PERIOD, false, move |b| {
        if b.actors()[i].is_alive() {
            let seat = b.actors()[i].field_seat();
            for a in b.actors_mut() {
                if a.field_seat() == seat
                    && a.is_alive()
                    && !a.is_enemy()
                    && !a.is_device()
                    && a.profession() == Some("TANK")
                {
                    let mut buff = Buff::new(TANK_AURA, json!({"defPct": tank_def}));
                    buff.left = AURA_DURATION;
                    a.put(buff);
                }
            }
        }
        true
    });
    // Module: DEF +20 % while blocking (kit.install, after the talents).
    let module_def = c.module_def;
    if module_def != 0. {
        b.every_owned_effect(i, 0.1, false, move |b| {
            let a = b.actor_mut(i);
            if a.is_alive() {
                let held = a.buffs().iter().any(|buff| buff.key == MODULE);
                if a.is_blocking() && !held {
                    a.put(Buff::new(MODULE, json!({"defPct": module_def})));
                } else if !a.is_blocking() && held {
                    a.remove(MODULE);
                }
            }
            true
        });
    }
}
