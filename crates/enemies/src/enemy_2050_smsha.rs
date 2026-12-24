use super::helpers::{area_allies, hurt};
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

// ChainBuff goes to the nearest enemy not yet visited; ties go to the one spawned first.
fn nearest_enemy(
    battle: &Battle,
    source: usize,
    (x, y): (f64, f64),
    range: f64,
    seen: &[usize],
) -> Option<usize> {
    battle
        .actors()
        .iter()
        .enumerate()
        .filter(|&(i, actor)| {
            i != source
                && actor.is_enemy()
                && actor.is_alive()
                && !actor.is_hidden()
                && !seen.contains(&i)
                && actor.overlaps_circle(x, y, range)
        })
        .min_by(|(_, a), (_, b)| {
            hypot(a.x - x, a.y - y)
                .total_cmp(&hypot(b.x - x, b.y - y))
                .then_with(|| a.deployment().cmp(&b.deployment()))
        })
        .map(|(i, _)| i)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        if let Some(p) = ability.config::<Params>() {
            tick_skill(battle.actor_mut(source), "ChainBuff", num(&p.skill, "initCooldown", 0.));
        }
    }),
    // The main hit applies cold. The attack then jumps between allies, never hitting the same one twice.
    dealt: Some(|battle, source, target, ability, _, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        if p.cold > 0. {
            battle.apply_status(Some(source), target, StatusEvent::new(Status::Cold, p.cold));
        }
        let mut seen = vec![target];
        let mut prev = target;
        for jump in 1..p.count {
            let (x, y) = battle.actors()[prev].position();
            let next = area_allies(battle, source, x, y, p.range).find(|i| !seen.contains(i));
            let Some(next) = next else { break };
            let amount = battle.actors()[source].attack() * powi(p.scale, jump);
            hurt(battle, Some(source), next, amount, DamageType::Arts);
            if p.cold > 0. && battle.actors()[next].is_alive() {
                battle.apply_status(Some(source), next, StatusEvent::new(Status::Cold, p.cold));
            }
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
        let start = if start > 0. { start } else { 3.5 }; // default range for the first target
        nearest_enemy(battle, source, actor.position(), start, &[])?;
        let bb = p.skill["bb"].clone();
        let range = num(&bb, "projectile_range", p.range);
        let max = num(&bb, "chain.max_target", 3.).ceil() as usize;
        // Attack speed can shorten the 1.667 s cast but never lengthen it; the chain leaves 0.467 s in.
        let cast = Cast::AttackSpeed { clip: CLIP, max_scale: Some(1.) };
        let e = battle.actor_mut(source);
        let seconds = cast.seconds(e);
        begin_skill(e, "ChainBuff", num(&p.skill, "cooldown", 0.), seconds);
        let at = cast.at(e, 14. / 30.);
        on_skill_event(battle, source, "ChainBuff", at, move |battle| {
            let position = battle.actors()[source].position();
            let mut target = nearest_enemy(battle, source, position, start, &[]);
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
                target = nearest_enemy(battle, source, battle.actors()[i].position(), range, &seen);
            }
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
