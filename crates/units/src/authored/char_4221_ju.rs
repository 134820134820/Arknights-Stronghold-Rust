use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::collections::HashSet;

pub(super) const SKILLS: &[&str] = &["skchr_ju_1", "skchr_ju_2"];
pub(super) const DYING: &str = "saga:dying";

#[derive(Debug)]
struct Ju {
    dying_sp: f64,
    dying_life: f64,
    dying_speed: f64,
    heavy_mass: f64,
    heavy_scale: f64,
    follow_up: Option<(f64, f64)>,
}

#[derive(Debug)]
struct Dying {
    until: f64,
    hidden: bool,
}

#[derive(Default, Debug)]
struct FollowUp {
    seen: HashSet<usize>,
    queue: Vec<(usize, f64)>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    skill.attack.enabled = true;
    let follow_up = if skill.id == SKILLS[0] {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(n(bb, "atk_scale_s1", 1.));
        None
    } else {
        skill.kind = SkillKind::Duration;
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        skill.max_targets = Some(n(bb, "attack@max_target_s2", 2.).max(1.) as usize);
        Some((n(bb, "hp_ratio", 0.5), n(bb, "atk_scale_s2_extra", 1.)))
    };
    unit.profile.skip_enemy_buff = Some(DYING);
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(std::sync::Arc::new(Ju {
        dying_sp: n(t, "sp", 0.),
        dying_life: n(t, "interval", 10.),
        dying_speed: (1. + n(t, "move_speed", 0.)).max(0.),
        heavy_mass: n(t, "value", f64::INFINITY),
        heavy_scale: n(t, "atk_scale", 1.),
        follow_up,
    }));
    Ok(())
}

// The timed heavy-injury state, shared by the operators who can put an ally into it.
pub(super) fn apply_dying(
    battle: &mut Battle,
    source: usize,
    target: usize,
    life: f64,
    speed: f64,
) {
    // Only one cripple effect can occupy the
    // same group. The salt cannon already holds
    // one, so it rejects the incoming cripple.
    if battle.actors()[target].buffs().iter().any(|b| b.key == "cripple1") {
        return;
    }
    let until = battle.time() + life;
    let actor = battle.actor_mut(target);
    let hidden = actor.is_hidden();
    actor.content_mut().insert(Dying { until, hidden });
    let mut buff = Buff::new(DYING, json!({"moveMul":speed,"hpRegen":-1.0e9}));
    buff.flags = json!({"unblockable":true,"healFree":true,"noHeal":true});
    buff.source = Some(source);
    buff.ticker = Some(simcore_engine::engine::BuffTicker {
        interval: 0.,
        acc: 0.,
        data: 0.,
        tick: tick_dying,
    });
    actor.put(buff);
}

fn tick_dying(battle: &mut Battle, j: usize, _: &Buff) {
    let now = battle.time();
    let actor = battle.actor_mut(j);
    let hidden = actor.is_hidden();
    let Some(state) = actor.content_mut().get_mut::<Dying>() else {
        return;
    };
    if !hidden && (state.hidden || now + 1e-9 >= state.until) {
        battle.knock_out(j);
    } else {
        state.hidden = hidden;
    }
}

fn tick_skill(battle: &mut Battle, i: usize, gate: f64, scale: f64) {
    let foes = battle.current_range_targets(i, true, false, Some(TargetPriority::Heaviest), 0);
    let now = battle.time();
    let mut state = std::mem::take(
        battle
            .actor_mut(i)
            .content_mut()
            .get_or_default::<FollowUp>(),
    );
    for &j in &foes {
        if battle.actors()[j].hp_below(gate) && state.seen.insert(j) {
            state.queue.push((j, now + 0.5));
        }
    }
    state.queue.retain(|&(j, due)| {
        if now + 1e-9 < due {
            return true;
        }
        let target = &battle.actors()[j];
        if target.is_alive() && target.hp_below(gate) && foes.contains(&j) {
            let mut damage = DamageEvent::new(
                Some(i),
                DamageType::Phys,
                battle.actors()[i].attack() * scale,
            );
            damage.is_skill = true;
            damage.tags.push("ju:extra");
            battle.deal_damage(j, damage);
        }
        false
    });
    battle.actor_mut(i).content_mut().insert(state);
}

fn install_owner(b: &mut Battle, owner: usize) {
    let cfg = b.actors()[owner].unit_config::<Ju>().unwrap();
    let (heavy, s2) = (
        cfg.heavy_scale > 1. && cfg.heavy_mass.is_finite(),
        cfg.follow_up.is_some(),
    );
    let hooks = b.hooks_mut();
    hooks
        .on_fatal
        .on_owned(owner, 0, false, |battle, j, damage, _, prevented| {
            let target = &battle.actors()[j];
            if !target.is_enemy() || target.buffs().iter().any(|b| b.key == DYING) {
                return;
            }
            let i = battle.hook_owner().unwrap();
            if damage.source != Some(i) && damage.credit != Some(i) {
                return;
            }
            let cfg = battle.actors()[i].unit_config::<Ju>().unwrap();
            let (life, speed) = (cfg.dying_life, cfg.dying_speed);
            *prevented = true;
            apply_dying(battle, i, j, life, speed);
        });
    hooks
        .on_kill_victim
        .on_owned(owner, 0, false, |battle, killer, j| {
            let Some(killer) = killer else { return };
            let source = battle.actors()[j]
                .buffs()
                .iter()
                .find(|b| b.key == DYING)
                .and_then(|b| b.source);
            let i = battle.hook_owner().unwrap();
            if source == Some(i) {
                let sp = battle.actors()[i].unit_config::<Ju>().unwrap().dying_sp;
                battle.gain_skill_points(killer, sp, SpSource::Talent, SpGainOptions::default());
            }
        });
    if heavy {
        hooks
            .on_damage_hit
            .on_owned(owner, 0, false, |battle, j, damage| {
                let i = battle.hook_owner().unwrap();
                // Against a sufficiently heavy target, scale the
                // damage before defence. Skill damage also qualifies.
                if damage.source != Some(i) {
                    return;
                }
                let cfg = battle.actors()[i].unit_config::<Ju>().unwrap();
                if battle.actors()[j].mass() >= cfg.heavy_mass {
                    damage.amount *= cfg.heavy_scale;
                }
            });
    }
    hooks
        .on_before_attack
        .on_owned(owner, 0, false, |battle, i, targets, is_skill, _| {
            if battle.hook_owner() == Some(i)
                && is_skill
                && battle.actors()[i]
                    .unit_config::<Ju>()
                    .is_some_and(|cfg| cfg.follow_up.is_none())
            {
                targets.retain(|&j| battle.actors()[j].hp() / battle.actors()[j].max_hp() <= 0.5);
            }
        });
    if s2 {
        hooks
            .on_skill_open
            .on_owned(owner, 0, false, |battle, i, skill| {
                if battle.hook_owner() == Some(i) && skill.id == SKILLS[1] {
                    battle
                        .actor_mut(i)
                        .content_mut()
                        .insert(FollowUp::default());
                }
            });
        hooks
            .on_skill_tick
            .on_owned(owner, 0, false, |battle, i, _| {
                if battle.hook_owner() != Some(i) {
                    return;
                }
                if let Some((gate, scale)) = battle.actors()[i]
                    .unit_config::<Ju>()
                    .and_then(|cfg| cfg.follow_up)
                {
                    tick_skill(battle, i, gate, scale);
                }
            });
    }
}
