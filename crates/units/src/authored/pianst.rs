use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, hooks::Hooks};

pub(super) const SKILLS: &[&str] = &["skchr_pianst_1", "skchr_pianst_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    if skill.id == SKILLS[0] {
        attack_bonus(skill, bb);
        push_mod(&mut skill.mods, "resMul", 1. + val("magic_resistance", 0.));
    } else {
        push_mod(&mut skill.mods, "hpPct", val("max_hp", 0.));
        push_mod(&mut skill.mods, "taunt", val("taunt_level", 0.));
    }
    skill.attack.enabled = true;
    skill.attack.damage = Some(DamageType::Arts);
    unit.kit_config = Some(std::sync::Arc::new(EchoContent {
        reflection: n(t, "atk_scale", 0.0),
        skill_hit: n(tb, "atk_scale", 0.0),
        stack: if skill.id == SKILLS[1] {
            val("atk", 0.)
        } else {
            0.
        },
        max_stacks: val("max_stack_cnt", 10.0).max(1.0) as usize,
        delay: val("interval", 18.6),
        burst: val("atk_scale", 1.0),
    }));
    let res = n(t, "magic_resistance", 0.0);
    if res != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "pianst:echo".into(),
            mods: vec![("resFlat".into(), res)],
        });
    }
    Ok(())
}

const STACK: &str = "pianst:stack";

#[derive(Clone, Copy, Debug)]
struct EchoContent {
    reflection: f64,
    skill_hit: f64,
    stack: f64,
    max_stacks: usize,
    burst: f64,
    delay: f64,
}

fn echo(battle: &Battle, i: usize) -> Option<EchoContent> {
    battle.actors()[i].unit_config::<EchoContent>().copied()
}

fn extra_arts(battle: &mut Battle, source: usize, target: usize, scale: f64, tag: &'static str, attack_type: AttackType) {
    let mut hit = DamageEvent::classified(
        Some(source),
        DamageType::Arts,
        battle.actors()[source].s.atk * scale,
        DamagePath::NotApplicable,
        attack_type,
    );
    hit.is_skill = true;
    hit.tags.push(tag);
    battle.deal_damage(target, hit);
}

fn echo_before_damage(battle: &mut Battle, target: usize, hit: &mut DamageEvent) {
    let Some(source) = hit.source else {
        return;
    };
    if hit
        .tags
        .iter()
        .any(|tag| matches!(*tag, "pianst:echo" | "pianst:trait"))
    {
        return;
    }
    let owner = battle.hook_owner().unwrap();
    let cfg = echo(battle, owner).unwrap();
    if target == owner && battle.actors()[source].is_enemy() && battle.actors()[source].alive {
        if hit.normal_or_splash() && hit.kind == DamageType::Arts && cfg.reflection > 0. {
            extra_arts(battle, target, source, cfg.reflection, "pianst:echo", AttackType::Normal);
        }
        if hit.amount > 0.
            && hit.kind != DamageType::Element
            && cfg.skill_hit > 0.
            && battle.actors()[target].active
            && battle.actors()[source].alive
        {
            extra_arts(battle, target, source, cfg.skill_hit, "pianst:trait", AttackType::Normal);
        }
    }
    if source == owner
        && cfg.skill_hit > 0.
        && hit.is_attack()
        && battle.actors()[source].active
        && battle.actors()[target].alive
    {
        extra_arts(battle, source, target, cfg.skill_hit, "pianst:trait", AttackType::Addition);
    }
}

fn echo_on_damage(battle: &mut Battle, target: usize) {
    if !battle.actors()[target].active {
        return;
    }
    let Some(echo) = echo(battle, target).filter(|e| e.stack > 0.0) else {
        return;
    };
    let a = battle.actor_mut(target);
    if let Some(mut b) = a.buffs().iter().find(|b| b.key == STACK).cloned() {
        b.stacks = (b.stacks + 1).min(echo.max_stacks);
        a.put(b);
    } else {
        a.put(Buff::new(STACK, json!({"atkPct":echo.stack})));
    }
}

const BURST_RANGE: [[i32; 2]; 13] = [
    [-2, 0],
    [0, -2],
    [0, 2],
    [2, 0],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [1, -1],
    [1, 0],
    [1, 1],
];

fn burst(battle: &mut Battle, source: usize, targets: &[usize]) {
    let Some(echo) = echo(battle, source) else {
        return;
    };
    let amount = battle.actors()[source].s.atk * echo.burst;
    for &target in targets {
        if !battle.actors()[target].alive {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(source), DamageType::Arts, amount,
            DamagePath::Melee,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags.push("skill");
        battle.deal_damage(target, hit);
    }
}
#[derive(Default, Debug)]
struct Activation(u64);

const FINAL_PRE_DELAY: f64 = 0.5;

fn under_way(b: &Battle, i: usize, activation: u64) -> bool {
    let a = &b.actors()[i];
    a.alive && a.active && a.content.get::<Activation>().is_some_and(|s| s.0 == activation)
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.install_unit.on(0, false, |b, i| {
        let Some(cfg) = echo(b, i) else { return };
        b.hooks_mut()
            .on_damage_hit
            .on_owned(i, 0, false, echo_before_damage);
        if cfg.stack > 0. {
            b.hooks_mut()
                .on_damage_landing
                .to_unit(i, 0, false, |b, t, hit, _| {
                    if b.hook_owner() == Some(t) && hit.normal_or_splash() {
                        echo_on_damage(b, t);
                    }
                });
        }
    });
    hooks.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != SKILLS[1] {
            return;
        }
        let Some(cfg) = echo(b, i) else {
            return;
        };
        let delay = cfg.delay.min((b.actors()[i].time_left() - 0.05).max(0.));
        let seq = b.actor_mut(i).content_mut().get_or_default::<Activation>();
        seq.0 += 1;
        let seq = seq.0;
        b.after_effect(delay, false, move |b| {
            if !under_way(b, i, seq) {
                return;
            }
            // Mode 3 never attacks, so no regular attack can follow the final burst.
            b.switch_attack_mode(i, 3);
            // She has to be able to attack at this moment. From then on only her exit stops the burst.
            if cannot_attack(b, i) {
                return;
            }
            let targets = b.grid_targets(i, &BURST_RANGE, false);
            b.after_effect(FINAL_PRE_DELAY, false, move |b| {
                if under_way(b, i, seq) {
                    burst(b, i, &targets);
                }
            });
        });
    });
    hooks.on_before_skill_cleanup.on(0, false, |b, i| {
        if echo(b, i).is_some() {
            b.actor_mut(i).remove(STACK);
        }
    });
}
