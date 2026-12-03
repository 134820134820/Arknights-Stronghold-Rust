use super::helpers::{area_allies_in_cross, hurt};
use super::*;
#[derive(Debug)]
pub(super) struct Params {
    skill: Value,
    rage: Value,
    charge: bool,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let charge = input.key == "enemy_1513_dekght";
    Params {
        skill: input
            .skill(if charge {
                "ChargeAttack"
            } else {
                "TripleAttack"
            })
            .clone(),
        charge,
        rage: json!({"atkPct":input.talent_or("triggerrage.atk",0.),"aspd":input.talent_or("triggerrage.attack_speed",0.),"movePct":input.talent_or("triggerrage.move_speed",0.)}),
    }
}
fn cast_charge(battle: &mut Battle, source: usize, skill: &Value) -> Option<f64> {
    let target = battle.actors()[source].blocker()?;
    if !battle.actors()[target].is_alive() {
        return None;
    }
    let center = battle.actors()[target].tile();
    let bb = &skill["bb"];
    let duration = num(bb, "duration", 0.);
    let scale = num(bb, "dekght[aoe].atk_scale", num(bb, "atk_scale", 1.));
    let actor = battle.actor_mut(source);
    actor
        .content_mut()
        .insert(SkillCooldown(num(skill, "cooldown", 0.).max(DT)));
    let mut buff = Buff::new("ab:charging", Value::Null);
    buff.flags = json!({"disarm": true});
    buff.left = duration;
    actor.put(buff);
    battle.after_effect(duration, false, move |b| {
        let actor = &b.actors()[source];
        if !actor.is_alive() || actor.flag(Flag::Stun) {
            return;
        }
        let targets: Vec<_> = area_allies_in_cross(b, source, center).collect();
        for target in targets {
            let amount = b.actors()[source].attack() * scale;
            hurt(b, Some(source), target, amount, DamageType::Phys);
        }
    });
    Some(0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    companion_death: Some(|b, i, j, a, _reason| {
        if i != j
            && b.actors()[j].key().contains("enemy_1513_dekght")
            && !b.actors()[i]
                .buffs()
                .iter()
                .any(|buff| buff.key == "ab:rage")
        {
            let mut buff = Buff::new("ab:rage", a.config::<Params>().unwrap().rage.clone());
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
    }),
    attack_profile: Some(|_, ability| EnemyAttackProfile {
        max_targets: ability.config::<Params>().filter(|p| !p.charge).map(|_| 2),
        ..Default::default()
    }),
    prepare_strike: Some(|battle, source, ability, targets, _| {
        if let Some(&target) = targets.first()
            && ability.config::<Params>().is_some_and(|p| p.charge)
        {
            for i in area_allies_in_cross(battle, source, battle.actors()[target].tile()) {
                if !targets.contains(&i) {
                    targets.push(i);
                }
            }
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let skill = &a.config::<Params>().unwrap().skill;
        tick_cooldown(b.actor_mut(i), num(skill, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, a, own_only| {
        const CLIP: f64 = 1.667;
        let p = a.config::<Params>()?;
        let skill = &p.skill;
        let e = &b.actors()[i];
        let left = e
            .content()
            .get::<SkillCooldown>()
            .map_or(num(skill, "initCooldown", 0.), |c| c.0);
        if skill.is_null() || left > 1e-9 || !e.can_cast_enemy_skill(b.time(), false) {
            return None;
        }
        if p.charge {
            return (!own_only).then(|| cast_charge(b, i, skill)).flatten();
        }
        let range = e.enemy_definition()?.range_radius;
        let targets = b.enemy_skill_targets(i, if range == 0. { 2.5 } else { range });
        if targets.is_empty() {
            return None;
        }
        b.actor_mut(i)
            .content_mut()
            .insert(SkillCooldown((num(skill, "cooldown", 0.) + CLIP).max(DT)));
        let delay = num(&skill["bb"], "dekght_2[aoe].interval", 0.);
        let scale = num(&skill["bb"], "dekght_2[aoe].atk_scale", 1.);
        for target in targets.into_iter().take(3) {
            let (r, c) = b.actors()[target].tile();
            b.after_effect(delay, false, move |b| {
                if !b.actors()[i].is_alive() {
                    return;
                }
                let area: Vec<_> = area_allies_in_cross(b, i, (r, c))
                    .filter(|&j| j != target)
                    .collect();
                for j in std::iter::once(target).chain(area) {
                    if b.actors()[j].is_alive() {
                        hurt(b, Some(i), j, b.actors()[i].attack() * scale, DamageType::Arts);
                    }
                }
            });
        }
        Some(CLIP)
    }),
    ..Hooks::EMPTY
};
