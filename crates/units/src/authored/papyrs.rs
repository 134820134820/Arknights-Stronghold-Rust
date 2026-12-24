use super::*;
use simcore_engine::engine::{Battle, Buff, Flag, hooks::Subscription};

pub(super) const SKILLS: &[&str] = &["skchr_papyrs_1", "skchr_papyrs_2"];

#[derive(Debug)]
struct Papyrs {
    shield: f64,
    duration: f64,
    boost: f64,
}

#[derive(Debug, Default)]
struct Lock {
    target: Option<usize>,
    attack_hook: Option<Subscription>,
    cleanup_hook: Option<Subscription>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    if skill.id == SKILLS[0] {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.heal_scale = Some(n(bb, "heal_scale", 1.0));
    } else {
        attack_bonus(skill, bb);
        bat_layered(
            &d["skill"],
            &mut skill.mods,
            bat_mod(
                n(bb, "base_attack_time", 0.0),
                n(&d["stats"], "bat", 1.0),
                false,
            ),
        );
        skill.attack.heal_chain_extra_hops =
            Some(n(bb, "attack@chain.extra_value", 0.0).max(0.0) as usize);
    }
    unit.install_owned_hooks = Some(install_papyrs);
    unit.kit_config = Some(std::sync::Arc::new(Papyrs {
        shield: n(talent, "attack@scale", 0.0),
        duration: n(talent, "attack@shield_duration", 8.0),
        boost: n(bb, "shield_scale_skill", 1.0),
    }));
    Ok(())
}

fn lock(b: &Battle, unit: usize) -> Option<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            *i != unit
                && !a.is_enemy()
                && a.alive
                && !a.hidden
                && !a.device
                && !a.flag(Flag::Isolated)
                && !a.flag(Flag::NoHeal)
                && !a.unit_content().is_some_and(|c| c.profile.no_heal)
                && b.in_current_range(unit, *i)
        })
        .min_by(|(_, a), (_, other)| {
            other
                .max_hp()
                .total_cmp(&a.max_hp())
                .then_with(|| a.deployment().cmp(&other.deployment()))
        })
        .map(|(i, _)| i)
}

fn locked_target(b: &Battle, unit: usize) -> Option<usize> {
    let target = b.actors()[unit].content.get::<Lock>()?.target?;
    let a = &b.actors()[target];
    // Moving an ally changes its deployment sequence without breaking Papyrs's lock.
    (a.alive && !a.hidden).then_some(target)
}

fn release_lock(b: &mut Battle, i: usize) {
    if let Some(lock) = b.actor_mut(i).content_mut().get_mut::<Lock>() {
        if let Some(hook) = lock.attack_hook.take() {
            hook.remove();
        }
        if let Some(hook) = lock.cleanup_hook.take() {
            hook.remove();
        }
        lock.target = None;
    }
}

fn install_papyrs(b: &mut Battle, unit: usize) {
    let actor = &b.actors()[unit];
    let shield = actor.unit_config::<Papyrs>().unwrap().shield;
    let s2 = actor
        .skill_definition()
        .is_some_and(|skill| skill.id == SKILLS[1]);
    let h = b.hooks_mut();
    if s2 {
        h.on_before_skill_activate
            .on_owned(unit, 0, false, |b, i, skill, cancel| {
                if b.hook_owner() == Some(i) && skill.id == SKILLS[1] && lock(b, i).is_none() {
                    *cancel = true;
                }
            });
    }
    if shield <= 0. {
        return;
    }
    h.on_heal
        .on_owned(unit, -10, false, |b, source, j, amount, opts| {
            let i = b.hook_owner().unwrap();
            if source != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let cfg = a.unit_config::<Papyrs>().unwrap();
            if *amount <= 0.0 || (i == j && opts.regen) {
                return;
            }
            let mut buff = Buff::new("papyrs:shield", Value::Null);
            buff.left = cfg.duration;
            buff.source = Some(i);
            // S1's shield_scale_skill for a heal its attack sent, though the one-shot skill ended as the shot left
            let skill = b.heal_shot_is_skill().unwrap_or(a.active);
            let grant = a.s.atk
                * cfg.shield
                * if skill && !a.content.get::<Lock>().is_some_and(|l| l.target.is_some()) {
                    cfg.boost
                } else {
                    1.0
                };
            // What is left of a bigger barrier stays, with its time renewed
            let held = b.actors()[j].buffs().iter().find(|f| f.key == buff.key).map_or(0., Buff::absorption);
            buff.set_absorption(grant.max(held));
            b.actor_mut(j).put(buff);
        });
}

pub(super) fn install(h: &mut Hooks) {
    // These skill-runtime callbacks also handle a copied S2.
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != SKILLS[1] {
            return;
        }
        release_lock(b, i);
        let Some(target) = lock(b, i) else { return };
        let h = b.hooks_mut();
        let attack_hook = h
            .on_before_attack
            .on_owned(i, 10, false, |b, i, targets, _, _| {
                if b.hook_owner() == Some(i)
                    && b.actors()[i].active
                    && let Some(j) = locked_target(b, i)
                    && b.in_current_range(i, j)
                {
                    targets.clear();
                    targets.push(j);
                }
            });
        let cleanup_hook = h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
            if b.hook_owner() == Some(i) {
                release_lock(b, i);
            }
        });
        b.actor_mut(i).content_mut().insert(Lock {
            target: Some(target),
            attack_hook: Some(attack_hook),
            cleanup_hook: Some(cleanup_hook),
        });
    });
    h.on_skill_tick.on(0, false, |b, i, skill| {
        if skill.id == SKILLS[1] && locked_target(b, i).is_none() {
            b.end_skill(i);
        }
    });
}
