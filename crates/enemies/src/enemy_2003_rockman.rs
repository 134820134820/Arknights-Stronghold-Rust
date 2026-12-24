use super::*;
use simcore_engine::engine::EnemyShotTarget;
use simcore_model::combat::Status;

#[derive(Clone, Debug)]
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
        tick_skill(b.actor_mut(i), "StunAttack", num(skill, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, ability, _| {
        const CLIP: f64 = 70. / 30.;
        let p = ability.config::<Params>().unwrap();
        let skill = &p.skill;
        let e = &b.actors()[i];
        let left = skill_timer(e, "StunAttack").unwrap_or(num(skill, "initCooldown", 0.));
        if skill.is_null() || left > 1e-9 || !can_cast_skill(e, b.time(), "StunAttack") {
            return None;
        }
        let target = b
            .enemy_skill_targets(i, p.radius)
            .into_iter()
            .find(|&j| !b.actors()[j].flag(Flag::Stun))?;
        let scale = num(&skill["bb"], "atk_scale", 1.);
        let stun = num(&skill["bb"], "stun", 0.);
        let e = b.actor_mut(i);
        begin_skill(e, "StunAttack", num(skill, "cooldown", 0.), Cast::Clip(CLIP).seconds(e));
        // The stone leaves 1.067 s into the cast and flies at speed 10.
        on_skill_event(b, i, "StunAttack", Cast::Clip(CLIP).at(&b.actors()[i], 32. / 30.), move |b| {
        b.enemy_projectile(
            i,
            EnemyShotTarget::Homing(target),
            10.,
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
        });
        Some(CLIP)
    }),
    ..Hooks::EMPTY
};
