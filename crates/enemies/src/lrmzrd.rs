use super::*;
use simcore_model::math::{cos, sin};
use std::f64::consts::PI;

const PICKUP: f64 = 0.25;
const SUMMON_CAST: Cast = Cast::Clip(1.5);
const CHARGE_CAP: usize = 3;
const ORBIT: f64 = 0.9;
const COLLISION: f64 = 0.45;
const SPIN: f64 = (50. * PI) / 180.;
const SOUL: &str = "enemy_1428_lrsoul";

#[derive(Clone, Debug)]
pub(super) struct Params {
    initial: f64,
    cooldown: f64,
    scale: f64,
    limit: usize,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("summonFireball");
    Params {
        initial: num(skill, "initCooldown", 0.),
        cooldown: num(skill, "cooldown", 0.),
        scale: num(&skill["bb"], "atk_scale", 1.),
        limit: num(&skill["bb"], "max_projectile_count", 3.) as usize,
    }
}

#[derive(Debug)]
struct Orbit {
    previous_x: Option<f64>,
    front: f64,
    charges: usize,
    fragments: Vec<f64>,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            previous_x: None,
            front: PI,
            charges: 0,
            fragments: Vec::new(),
        }
    }
}

fn tick(battle: &mut Battle, actor: usize, ability: &EnemyAbility) {
    let dt = battle.dt();
    let Some(params) = ability.config::<Params>() else {
        return;
    };
    let source = &battle.actors()[actor];
    let (x, y) = source.position();
    let hidden = source.is_hidden();
    let state = battle
        .actor_mut(actor)
        .content_mut()
        .get_or_default::<Orbit>();
    if let Some(px) = state.previous_x.replace(x)
        && (x - px).abs() > 1e-6
    {
        state.front = if x > px { 0. } else { PI };
    }
    if !hidden {
        for target in 0..battle.actors().len() {
            let state = battle
                .actor_mut(actor)
                .content_mut()
                .get_or_default::<Orbit>();
            if state.charges >= CHARGE_CAP {
                break;
            }
            let other = &battle.actors()[target];
            if other.key() == SOUL
                && other.is_alive()
                && !other.is_hidden()
                && !other.is_flying()
                && other.overlaps_circle(x, y, PICKUP)
            {
                battle
                    .actor_mut(actor)
                    .content_mut()
                    .get_or_default::<Orbit>()
                    .charges += 1;
                // Collecting a vortex kills it and runs its
                // death effects. No operator receives kill
                // credit or triggers an on-kill effect.
                battle.kill_wave_actor(target, None);
            }
        }
    }

    let state = battle
        .actor_mut(actor)
        .content_mut()
        .get_or_default::<Orbit>();
    let mut fragments = std::mem::take(&mut state.fragments);
    fragments.retain_mut(|angle| {
        *angle += SPIN * dt;
        let position = (x + cos(*angle) * ORBIT, y - sin(*angle) * ORBIT);
        let hit = helpers::area_allies(battle, actor, position.0, position.1, COLLISION).next();
        if let Some(target) = hit {
            let amount = battle.actors()[actor].attack() * params.scale;
            let mut damage = DamageEvent::classified(
                Some(actor), DamageType::Arts, amount,
                DamagePath::Ranged,
                AttackType::Normal,
            );
            damage.is_skill = true;
            damage.tags.push("enemyAbility");
            battle.deal_damage(target, damage);
        }
        hit.is_none()
    });

    let source = battle.actor_mut(actor);
    source.content_mut().get_or_default::<Orbit>().fragments = fragments;
    tick_skill(source, "summonFireball", params.initial);
}

/// Summoning a fireball needs a held soul charge and room for another fireball.
fn attack_turn(battle: &mut Battle, actor: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let params = ability.config::<Params>()?;
    let source = &battle.actors()[actor];
    let state = source.content().get::<Orbit>()?;
    if params.cooldown <= 0.
        || !skill_turn::ready(source, "summonFireball", params.initial)
        || !can_cast_skill(source, battle.time(), "summonFireball")
        || state.charges == 0
        || state.fragments.len() >= params.limit
    {
        return None;
    }
    let source = battle.actor_mut(actor);
    let seconds = SUMMON_CAST.seconds(source);
    begin_skill(source, "summonFireball", params.cooldown, seconds);
    // The fireball appears and its charge is spent 0.467 s into the clip.
    let (at, limit) = (SUMMON_CAST.at(source, 14. / 30.), params.limit);
    on_skill_event(battle, actor, "summonFireball", at, move |b| {
        let state = b.actor_mut(actor).content_mut().get_or_default::<Orbit>();
        if state.charges > 0 && state.fragments.len() < limit {
            state.charges -= 1;
            let front = state.front;
            state.fragments.push(front);
        }
    });
    Some(seconds)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    attack_turn: Some(attack_turn),
    tick_hidden: true,
    ..Hooks::EMPTY
};
