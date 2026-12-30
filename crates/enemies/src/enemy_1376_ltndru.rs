use super::helpers::{ally_centres_in_circle, projectile_hit};
use super::skill_sp::{self, SpSkill};
use super::*;

const CAST: Cast = Cast::AttackSpeed { clip: 1.5, max_scale: Some(1.) };
const ON_ATTACK: f64 = 0.666667;
const DELAY: f64 = 0.2;
const RADIUS: f64 = 2.;

pub(super) fn read(input: AbilityInput<'_>) -> SpSkill {
    SpSkill::read(&input, "aoeAttack")
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| a.config::<SpSkill>().unwrap().tick(b.actor_mut(i))),
    // The charged drumbeat goes off at the next attack even with nobody in range.
    attack_turn: Some(|b, i, a, _| {
        let skill = a.config::<SpSkill>()?;
        if !skill.available(&b.actors()[i], b.time()) {
            return None;
        }
        let seconds = skill.cast(b.actor_mut(i), CAST);
        on_skill_event(b, i, skill.timer(), CAST.at(&b.actors()[i], ON_ATTACK), move |b| {
            b.after_effect(DELAY, false, move |b| {
                let drummer = &b.actors()[i];
                if !drummer.is_alive() {
                    return;
                }
                let ((x, y), amount) = (drummer.position(), drummer.attack());
                let struck: Vec<_> = ally_centres_in_circle(b, i, x, y, RADIUS).collect();
                for j in struck {
                    projectile_hit(b, i, j, amount, DamageType::Arts);
                }
            });
        });
        Some(seconds)
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        radius: Some(1.5),
        ..Default::default()
    }),
    after_attack: Some(|b, i, _, targets, _| skill_sp::on_attack(b, i, targets)),
    ..Hooks::EMPTY
};
