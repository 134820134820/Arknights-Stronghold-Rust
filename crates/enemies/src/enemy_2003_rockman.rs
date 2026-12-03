use super::*;
use simcore_engine::engine::EnemyShotTarget;
use simcore_model::combat::Status;

#[derive(Debug)]
pub(super) struct Params {
    skill: Value,
    radius: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill("StunAttack").clone(),
        radius: num(input.record, "radius", 2.5),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let skill = &ability.config::<Params>().unwrap().skill;
        tick_cooldown(b.actor_mut(i), num(skill, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, ability, _| {
        const CLIP: f64 = 2.333;
        let p = ability.config::<Params>().unwrap();
        let skill = &p.skill;
        let e = &b.actors()[i];
        let left = e
            .content()
            .get::<SkillCooldown>()
            .map_or(num(skill, "initCooldown", 0.), |c| c.0);
        if skill.is_null() || left > 1e-9 || !e.can_cast_enemy_skill(b.time(), false) {
            return None;
        }
        let target = b
            .enemy_skill_targets(i, p.radius)
            .into_iter()
            .find(|&j| !b.actors()[j].flag(Flag::Stun))?;
        let scale = num(&skill["bb"], "atk_scale", 1.);
        let stun = num(&skill["bb"], "stun", 0.);
        b.actor_mut(i)
            .content_mut()
            .insert(SkillCooldown((num(skill, "cooldown", 0.) + CLIP).max(DT)));
        b.enemy_projectile(
            i,
            EnemyShotTarget::Homing(target),
            8.,
            false,
            move |b, target, _, _| {
                if let Some(j) = target.filter(|&j| b.actors()[j].is_alive()) {
                    helpers::hurt(
                        b,
                        Some(i),
                        j,
                        b.actors()[i].attack() * scale,
                        DamageType::Phys,
                    );
                    if b.actors()[j].is_alive() {
                        b.status(i, j, Status::Stun, stun);
                    }
                }
            },
        );
        Some(CLIP)
    }),
    ..Hooks::EMPTY
};
