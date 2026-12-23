use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Attr, Battle, Buff, BuffTicker, DT, DamageEvent, Flag};
use std::rc::Rc;

const S1: &str = "skchr_nymph_1";
const S2: &str = "skchr_nymph_2";
const S3: &str = "skchr_nymph_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const BURST: &str = "apoptosisBurst";

#[derive(Clone, Copy, Debug)]
struct Nymph {
    generic_element_ratio: f64,
    shock: Option<Shock>,
    soul: f64,
    skill_soul: f64,
    attack_per_stack: f64,
    max_stacks: usize,
    aspd_stacks: usize,
    field_wide: bool,
    attack_speed: f64,
    burst_sp: f64,
    burst_scale: f64,
    /// Interval of the talent's element damage (0.7 with module Y).
    soul_interval: f64,
    /// S1's extra element damage on a target in apoptosis burst.
    burst_extra: f64,
    /// S3 attack@split_atk_scale / magic_atk_scale: attacks on a target in apoptosis burst deal element damage.
    burst_element: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct Shock {
    fear: f64,
    radius: f64,
    scale: f64,
    element_ratio: f64,
}

#[derive(Debug, Default)]
struct KeyStacks(usize);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let soul = n(t0, "element_atk_scale", 0.);
    let mut generic_element_ratio = 0.;
    let mut burst_extra = 0.;
    let mut burst_element = None;
    let shock = match skill.id.as_str() {
        S1 => {
            attack_bonus(skill, bb);
            skill.attack.enabled = true;
            generic_element_ratio = n(bb, "attack@ep_damage_ratio", 0.);
            burst_extra = n(bb, "attack@extra_ep_damage_scale", 0.);
            None
        }
        S2 => {
            let scale = n(bb, "atk_scale", 1.);
            skill.kind = SkillKind::Charges;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(scale);
            // S2's shot can still deliver the blast to the target's original position, without a direct hit or fear.
            skill.attack.emit_to_input_position = true;
            Some(Shock {
                fear: n(bb, "fear", 0.),
                radius: n(bb, "projectile_range", 1.5),
                scale,
                element_ratio: n(bb, "ep_damage_ratio", 0.),
            })
        }
        _ => {
            *skill = generic_skill(d)?.ok_or("missing Nymph alternate skill")?;
            if skill.id == S3 {
                burst_element = Some(n(bb, "attack@split_atk_scale", 1.));
            }
            None
        }
    };
    unit.install_owned_hooks = Some(install_nymph);
    unit.kit_config = Some(Rc::new(Nymph {
        generic_element_ratio,
        shock,
        soul,
        skill_soul: n(bb, "element_atk_scale", soul),
        attack_per_stack: n(t1, "atk", 0.),
        max_stacks: n(t1, "max_stack_cnt", 10.).max(1.) as usize,
        // Attack speed activates at ten stacks even though
        // ATK can continue growing to twelve stacks.
        aspd_stacks: n(t1, "stack_cnt_check", n(t1, "max_stack_cnt", 10.)).max(1.) as usize,
        field_wide: !t1["stack_cnt_check"].is_null(),
        attack_speed: n(t1, "attack_speed", 0.),
        burst_sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
        burst_scale: n(&d["traitBb"], "damage_scale", 1.),
        soul_interval: n(t0, "nymph_t_1[ep_damage].interval", 1.).max(DT),
        burst_extra,
        burst_element,
    }));
    Ok(())
}

// Periodic elemental damage of the first talent, dealt only while the target's element burst lasts.
fn soul_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    if b.actors()[j].buffs.iter().any(|f| f.key == BURST) {
        let mut d = DamageEvent::new(
            Some(i),
            DamageType::Elemental,
            b.actors()[i].attack() * ticker.data,
        );
        d.element = Some("apoptosis");
        d.can_dodge = false;
        d.tags = vec!["talent", "elementDmg"];
        b.deal_damage(j, d);
    }
}

// Puts the first talent's periodic elemental damage on an enemy in element burst.
fn soul(b: &mut Battle, i: usize, j: usize, scale: f64) {
    let interval = b.actors()[i]
        .unit_config::<Nymph>()
        .map_or(1., |c| c.soul_interval);
    let a = &b.actors()[j];
    let Some(burst) = a.buffs.iter().find(|f| f.key == BURST) else {
        return;
    };
    if scale <= 0. {
        return;
    }
    let key = format!("nymph:soul:{}", i + 1);
    let mut buff = a
        .buffs
        .iter()
        .find(|f| f.key == key)
        .cloned()
        .unwrap_or_else(|| {
            let mut f = Buff::new(&key, Value::Null);
            f.left = 0.1; // a new talent buff lasts at least 0.1 s
            f.source = Some(i);
            f.ticker = Some(BuffTicker {
                interval,
                acc: 0.,
                data: scale,
                tick: soul_tick,
            });
            f
        });
    buff.left = buff.left.max(burst.left);
    if let Some(ticker) = &mut buff.ticker {
        ticker.data = ticker.data.max(scale);
    }
    b.actor_mut(j).put(buff);
}

fn install_nymph(b: &mut Battle, owner: usize) {
    let cfg = *b.actors()[owner].unit_config::<Nymph>().unwrap();
    if cfg.burst_sp > 0. {
        // The module accepts every recovery type. All matching
        // enemies feed the same override key on the caster.
        b.every_owned_effect(owner, DT, false, move |b| {
            let key = "nymph:burstSp";
            let a = &b.actors()[owner];
            let present = a.buffs().iter().any(|f| f.key == key);
            let enabled = a.is_alive() && !a.is_hidden() && b.actors().iter().enumerate().any(|(j, e)| {
                e.is_enemy() && e.is_alive() && !e.is_hidden()
                    && e.flag(Flag::BurstLock) && b.body_in_current_range(owner, j)
            });
            if enabled && !present {
                b.actor_mut(owner).put(Buff::new(key, json!({"spRecoveryFlat": cfg.burst_sp})));
            } else if !enabled && present {
                b.actor_mut(owner).remove(key);
            }
            true
        });
    }
    let h = b.hooks_mut();
    // First talent: any damage she deals can apply the periodic elemental damage.
    h.on_damage_taken
        .on_owned(owner, 0, false, |b, j, d, amount| {
            let i = b.hook_owner().unwrap();
            if d.source != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Nymph>().copied() else {
                return;
            };
            if !b.actors()[j].is_enemy() || !d.is_attack || d.kind == DamageType::Element {
                return;
            }
            if b.actors()[j].alive {
                if let Some(shock) = c.shock.filter(|_| d.is_skill) {
                    let mut element = DamageEvent::new(
                        Some(i),
                        DamageType::Element,
                        amount * shock.element_ratio,
                    );
                    element.element = Some("apoptosis");
                    b.deal_damage(j, element);
                }
                soul(b, i, j, if d.is_skill { c.skill_soul } else { c.soul });
            }
        });
    // Second talent: the stacks start from zero on each deployment.
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().insert(KeyStacks::default());
        }
    });
    // Second talent: a 凋亡 burst on an enemy in range gives a stack.
    h.on_element_burst
        .on_owned(owner, 0, false, |b, _, _, j, element| {
            if element != "apoptosis" || !b.actors()[j].is_enemy() {
                return;
            }
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Nymph>().copied() else {
                return;
            };
            // An enemy that cannot be targeted when its burst starts gives no stack.
            if !a.alive || a.hidden || (!c.field_wide && !b.body_in_current_range(i, j)) || b.actors()[j].is_target_free()
            {
                return;
            }
            let a = b.actor_mut(i);
            let state = a.content_mut().get_or_default::<KeyStacks>();
            state.0 = (state.0 + 1).min(c.max_stacks);
            let count = state.0;
            let aspd = if c.field_wide && count >= c.aspd_stacks {
                c.attack_speed
            } else {
                0.
            };
            a.put(Buff::new(
                "nymph:key",
                json!({"atkPct":c.attack_per_stack * count as f64,"aspd":aspd}),
            ));
        });
    if cfg.burst_scale > 1. {
        // Module talent: her hits on enemies in element burst are scaled.
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, d| {
            if d.source != b.hook_owner() {
                return;
            }
            if let Some(c) = d.source.and_then(|i| b.actors()[i].unit_config::<Nymph>())
                && c.burst_scale > 1.
                && b.actors()[j].flag(Flag::BurstLock)
            {
                d.multiplier *= c.burst_scale;
            }
        });
    }
    if cfg.burst_element.is_some() {
        // skchr_nymph_3 "若目标处于凋亡损伤爆发期间，攻击造成元素伤害": attack@magic_atk_scale 0 drops the arts part
        // and attack@split_atk_scale puts that share on element damage instead.
        h.on_damage_hit.on_owned(owner, 100, false, |b, j, d| {
            let Some(i) = d.source.filter(|&i| b.hook_owner() == Some(i)) else {
                return;
            };
            let Some(split) = b.actors()[i]
                .unit_config::<Nymph>()
                .and_then(|c| c.burst_element)
            else {
                return;
            };
            let a = &b.actors()[i];
            if d.is_attack
                && d.kind == DamageType::Arts
                && a.active
                && a.skill_definition().is_some_and(|k| k.id == S3)
                && b.actors()[j].is_enemy()
                && b.actors()[j].buffs.iter().any(|f| f.key == BURST)
            {
                d.kind = DamageType::Elemental;
                d.amount *= split;
            }
        });
    }
    h.on_attack_landed
        .on_owned(owner, 0, false, |b, i, centre, impact| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(shock) = b.actors()[i].unit_config::<Nymph>().and_then(|c| c.shock) else {
                return;
            };
            if !impact.is_skill() {
                return;
            }
            if let Some(j) = impact.main_target().filter(|&j| b.actors()[j].alive) {
                b.status(i, j, Status::Fear, shock.fear);
            }
            if shock.radius > 0. {
                let caster = &b.actors()[i];
                let amount = caster.attack() * shock.scale * caster.mul(Attr::AtkScaleMul);
                // The second hit comes 0.33 s later and includes the main target.
                b.after_effect(0.33, false, move |b| {
                    for target in b.foes_overlapping_circle(centre, shock.radius) {
                        let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
                        hit.off_target = true;
                        hit.is_attack = true;
                        hit.is_skill = true;
                        b.deal_damage(target, hit);
                    }
                });
            }
        });
    // First talent: attack hits use S1's `attack@ep_damage_ratio`.
    h.on_attack_hit
        .on_owned(owner, 0, false, |b, i, j, impact| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Nymph>() else {
                return;
            };
            let amount = impact.main_damage_dealt * c.generic_element_ratio;
            let extra = c.burst_extra;
            if impact.is_skill() && b.actors()[j].alive && amount > 0. {
                let mut element = DamageEvent::new(Some(i), DamageType::Element, amount);
                element.element = Some("apoptosis");
                element.tags = vec!["skill"];
                b.deal_damage(j, element);
            }
            // During the skill, a target recovering from a necrosis burst takes
            // extra elemental damage equal to extra_ep_damage_scale times ATK.
            let a = &b.actors()[i];
            if extra > 0.
                && impact.is_skill()
                && a.active
                && b.actors()[j].alive
                && b.actors()[j].buffs.iter().any(|f| f.key == BURST)
            {
                let mut d = DamageEvent::new(Some(i), DamageType::Elemental, a.attack() * extra);
                d.element = Some("apoptosis");
                d.attack_type = AttackType::Buff;
                d.can_dodge = false;
                d.tags = vec!["skill", "elementDmg"];
                b.deal_damage(j, d);
            }
        });
}
