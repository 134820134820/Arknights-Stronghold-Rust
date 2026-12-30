use super::helpers::missile;
use super::skill_sp::{self, SpSkill};
use super::*;
use simcore_engine::engine::EnemyShotTarget;

/// The powered shot has a 2 s animation that attack speed can shorten but never lengthen, and fires 1.5 s in.
const CLIP: f64 = 2.;
const ON_ATTACK: f64 = 1.5;
/// Flight speed of the powered shot, in tiles per second.
const SHOT_SPEED: f64 = 10.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    erosion: burn_hit::Params,
    skill: SpSkill,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = SpSkill::read(&input, "PowerAttack");
    let scale = num(skill.bb(), "atk_scale", 1.);
    Params { erosion: burn_hit::read(input), skill, scale }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        radius: Some(f64::INFINITY),
        ..Default::default()
    }),
    dealt: Some(|b, i, j, a, _, _| {
        let p = a.config::<Params>().unwrap();
        burn_hit::apply(b, i, j, p.erosion);
    }),
    after_attack: Some(|b, i, _, targets, _| skill_sp::on_attack(b, i, targets)),
    tick_hidden: true,
    tick: Some(|b, i, a| a.config::<Params>().unwrap().skill.tick(b.actor_mut(i))),
    // The powered shot replaces a normal attack on the same target and deals physical damage at `atk_scale`.
    attack_turn: Some(|b, i, a, own_only| {
        let p = a.config::<Params>()?;
        if own_only || !p.skill.available(&b.actors()[i], b.time()) {
            return None;
        }
        let target = b.enemy_skill_targets(i, f64::INFINITY).into_iter().find(|&j| !b.actors()[j].is_flying())?;
        let cast = Cast::AttackSpeed { clip: CLIP, max_scale: Some(1.) };
        let seconds = p.skill.cast(b.actor_mut(i), cast);
        let (scale, erosion) = (p.scale, p.erosion);
        on_skill_event(b, i, p.skill.timer(), cast.at(&b.actors()[i], ON_ATTACK), move |b| {
            let shot = b.payload(i);
            b.enemy_projectile(i, EnemyShotTarget::Homing(target), SHOT_SPEED, false, move |b, hit, _, _| {
                let Some(target) = hit.filter(|&j| b.actors()[j].is_alive()) else {
                    return;
                };
                missile(b, shot, target, scale, DamageType::Phys);
                let amount = shot.attack(b) * erosion.ratio;
                let hit = shot.hit(b, DamageType::Element, amount, DamagePath::NotApplicable, AttackType::None);
                helpers::element_hit(b, target, hit, erosion.element);
            });
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
