// enemy_1362_dfat / _2: the stunning strike skill, and the zombie it leaves when it dies.
use super::helpers::{area_allies, hurt};
use super::skill_sp::{self, SpSkill};
use super::*;
use simcore_model::combat::Status;

/// StunAttack's 1.6 s clip speeds up with attack speed but never slows below normal; it strikes at 0.566667 s.
const CLIP: f64 = 1.6;
const ON_ATTACK: f64 = 17. / 30.;
/// StunAttack's target radius.
const RADIUS: f64 = 1.;

pub(super) fn read(a: AbilityInput<'_>) -> SpSkill {
    SpSkill::read(&a, "StunAttack")
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    after_attack: Some(|b, i, _, targets, _| skill_sp::on_attack(b, i, targets)),
    tick_hidden: true,
    tick: Some(|b, i, a| a.config::<SpSkill>().unwrap().tick(b.actor_mut(i))),
    // StunAttack picks its own targets: the blocker and every ground ally within RADIUS, so the enemy also stops
    // to cast it when nothing blocks it. It strikes them all for 1 x ATK physical and stuns each for `stun` seconds.
    attack_turn: Some(|b, i, a, _| {
        let skill = a.config::<SpSkill>()?;
        let e = &b.actors()[i];
        if !skill.available(e, b.time()) {
            return None;
        }
        let (x, y) = e.position();
        let mut targets: Vec<usize> = e.blocker().filter(|&j| b.actors()[j].is_alive()).into_iter().collect();
        for j in area_allies(b, i, x, y, RADIUS) {
            if !targets.contains(&j) && !b.actors()[j].is_flying() {
                targets.push(j);
            }
        }
        if targets.is_empty() {
            return None;
        }
        let stun = simcore_model::json::number(&skill.bb()["stun"]).expect("StunAttack has no value stun");
        let cast = Cast::AttackSpeed { clip: CLIP, max_scale: Some(1.) };
        let seconds = skill.cast(b.actor_mut(i), cast);
        on_skill_event(b, i, skill.timer(), cast.at(&b.actors()[i], ON_ATTACK), move |b| {
            for &j in &targets {
                if !b.actors()[j].is_alive() {
                    continue;
                }
                hurt(
                    b, Some(i), j, b.actors()[i].attack(), DamageType::Phys,
                    DamagePath::Melee,
                    AttackType::Normal,
                );
                if b.actors()[j].is_alive() {
                    b.status(i, j, Status::Stun, stun);
                }
            }
        });
        Some(seconds)
    }),
    death: Some(|b, i, _, _| {
        b.replace_on_tile(i, 0., 1, 0.1, false);
    }),
    ..Hooks::EMPTY
};
