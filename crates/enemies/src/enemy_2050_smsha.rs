use super::helpers::{area_allies, by_hatred, projectile_hit};
use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::math::{hypot, powi};

const CLIP: f64 = 50. / 30.; // ChainBuff cast length

#[derive(Clone, Debug)]
pub(super) struct Params {
    skill: Value,
    cold: f64,
    range: f64,
    scale: f64,
    count: i32,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill("ChainBuff").clone(),
        cold: input.talent_or("Attack.attack@freeze", 0.),
        range: input.talent_or("Attack.attack@projectile_range", 1.6), // jump range of the attack's chain
        scale: input.talent_or("Attack.attack@chain.atk_scale", 1.),
        count: input.talent_or("Attack.attack@chain.max_target", 1.).ceil() as i32,
    }
}

fn others<'a>(
    battle: &'a Battle,
    source: usize,
    (x, y): (f64, f64),
    range: f64,
    seen: &'a [usize],
) -> impl Iterator<Item = usize> + 'a {
    (0..battle.actors().len()).filter(move |i| {
        let actor = &battle.actors()[*i];
        *i != source
            && actor.is_enemy()
            && actor.is_alive()
            && !actor.is_hidden()
            && !seen.contains(i)
            && actor.overlaps_circle(x, y, range)
    })
}

/// A chain projectile goes on to the nearest candidate, measured from its last target.
fn nearest(battle: &Battle, (x, y): (f64, f64), candidates: impl Iterator<Item = usize>) -> Option<usize> {
    let distance = |i: usize| {
        let (tx, ty) = battle.actors()[i].position();
        hypot(tx - x, ty - y)
    };
    candidates.min_by(|&p, &q| {
        distance(p)
            .total_cmp(&distance(q))
            .then_with(|| battle.actors()[p].deployment().cmp(&battle.actors()[q].deployment()))
    })
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        if let Some(p) = ability.config::<Params>() {
            tick_skill(battle.actor_mut(source), "ChainBuff", num(&p.skill, "initCooldown", 0.));
        }
    }),
    hit_out: Some(|battle, source, target, ability, hit| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        if hit.is_attack() && hit.path != DamagePath::NotApplicable && p.cold > 0. {
            battle.apply_status(Some(source), target, StatusEvent::new(Status::Cold, p.cold));
        }
    }),
    dealt: Some(|battle, source, target, ability, _, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let mut seen = vec![target];
        let mut prev = target;
        for jump in 1..p.count {
            let (x, y) = battle.actors()[prev].position();
            let left = area_allies(battle, source, x, y, p.range).filter(|i| !seen.contains(i));
            let next = nearest(battle, (x, y), left);
            let Some(next) = next else { break };
            let amount = battle.actors()[source].attack() * powi(p.scale, jump);
            if p.cold > 0. {
                battle.apply_status(Some(source), next, StatusEvent::new(Status::Cold, p.cold));
            }
            projectile_hit(battle, source, next, amount, DamageType::Arts);
            seen.push(next);
            prev = next;
        }
    }),
    // ChainBuff takes the place of a ready attack, even when no operator is in range.
    attack_turn: Some(|battle, source, ability, _| {
        let p = ability.config::<Params>()?;
        let actor = &battle.actors()[source];
        let left = skill_timer(actor, "ChainBuff").unwrap_or(num(&p.skill, "initCooldown", 0.));
        if p.skill.is_null() || left > 1e-9 || !can_cast_skill(actor, battle.time(), "ChainBuff") {
            return None;
        }
        let start = actor.enemy_definition()?.range_radius;
        let start = if start > 0. { start } else { 3.5 };
        others(battle, source, actor.position(), start, &[]).next()?;
        let bb = p.skill["bb"].clone();
        let range = num(&bb, "projectile_range", p.range);
        let (scale, fade) = (num(&bb, "atk_scale", 0.), num(&bb, "chain.atk_scale", 1.));
        let max = num(&bb, "chain.max_target", 3.).ceil() as usize;
        let cast = Cast::AttackSpeed { clip: CLIP, max_scale: Some(1.) };
        let e = battle.actor_mut(source);
        let seconds = cast.seconds(e);
        begin_skill(e, "ChainBuff", num(&p.skill, "cooldown", 0.), seconds);
        let at = cast.at(e, 14. / 30.);
        on_skill_event(battle, source, "ChainBuff", at, move |battle| {
            let position = battle.actors()[source].position();
            let mut target = others(battle, source, position, start, &[]).min_by(|&p, &q| by_hatred(battle, p, q));
            let mut seen = Vec::new();
            while let Some(i) = target.filter(|_| seen.len() < max) {
                seen.push(i);
                let mods = json!({
                    "movePct": num(&bb, "move_speed", 0.), // a multiplier
                    "aspd": num(&bb, "attack_speed", 0.),
                });
                let mut buff = Buff::new("ab:chainBuff", mods);
                buff.left = num(&bb, "duration", 0.);
                battle.actor_mut(i).put(buff);
                let jump = seen.len() as i32 - 1;
                let amount = battle.actors()[source].attack() * scale * powi(fade, jump);
                projectile_hit(battle, source, i, amount, DamageType::Arts);
                let from = battle.actors()[i].position();
                target = nearest(battle, from, others(battle, source, from, range, &seen));
            }
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
