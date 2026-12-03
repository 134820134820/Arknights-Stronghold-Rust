use super::*;
use simcore_model::math::hypot;

#[derive(Debug)]
pub(super) struct Params {
    grab: Value,
    fire: Value,
    max_ammo: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        grab: input.skill("KillOthers").clone(),
        fire: input.skill("FireWeapon").clone(),
        max_ammo: num(&input.record["sp"], "maxSp", 3.).max(1.),
    }
}

#[derive(Debug)]
struct Cloud {
    grab_left: f64,
    fire_left: f64,
    ammo: f64,
}

fn targets(battle: &Battle, i: usize) -> Vec<usize> {
    (0..battle.actors().len())
        .filter(|&j| battle.enemy_can_target(i, j, true))
        .collect()
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        let p = ability.config::<Params>().unwrap();
        actor.content_mut().insert(Cloud {
            grab_left: num(&p.grab, "initCooldown", 0.),
            fire_left: num(&p.fire, "initCooldown", 0.),
            ammo: 0.,
        });
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        let now = battle.time();
        let actor = battle.actor_mut(i);
        let state = actor.content_mut().get_mut::<Cloud>().unwrap();
        state.grab_left -= DT;
        state.fire_left -= DT;
        if state.grab_left > 1e-9 || p.grab.is_null() || !actor.can_cast_enemy_skill(now, true) {
            return;
        }
        let (x, y) = actor.position();
        let bb = &p.grab["bb"];
        let radius = num(bb, "range_radius", 1.5) * 2.5;
        let mut prey: Vec<_> = battle
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(j, target)| {
                let def = target.enemy_definition()?;
                (i != j
                    && target.is_alive()
                    && !target.is_hidden()
                    && target.is_flying()
                    && def.rank == "NORMAL"
                    && target.spawn_tag() != Some("boss")
                    && target.body_near(x, y, radius)
                    && !target.buffs().iter().any(|buff| buff.key == "ab:devoured"))
                .then(|| {
                    let (tx, ty) = target.position();
                    (j, hypot(tx - x, ty - y))
                })
            })
            .collect();
        if prey.is_empty() {
            return;
        }
        prey.sort_by(|a, b| a.1.total_cmp(&b.1));
        prey.truncate(3);
        let duration = num(bb, "duration", 4.);
        let gain = num(bb, "sp", 1.);
        let cap = p.max_ammo;
        let actor = battle.actor_mut(i);
        actor.content_mut().get_mut::<Cloud>().unwrap().grab_left =
            num(&p.grab, "cooldown", 0.).max(DT);
        let mut bind = Buff::new("ab:grabbing", Value::Null);
        bind.left = duration;
        bind.flags = json!({"bind": true, "noMove": true});
        actor.put(bind);
        battle.after_effect(0.5, false, move |battle| {
            if !battle.actors()[i].is_alive() {
                return;
            }
            for (j, _) in prey {
                if !battle.actors()[j].is_alive() {
                    continue;
                }
                let mut buff = Buff::new("ab:devoured", Value::Null);
                buff.left = duration;
                buff.flags = json!({"bind": true, "noMove": true, "disarm": true});
                battle.actor_mut(j).put(buff);
                battle.after_effect(duration, false, move |battle| {
                    if battle.actors()[i].is_alive() && battle.actors()[j].is_alive() {
                        let state = battle
                            .actor_mut(i)
                            .content_mut()
                            .get_mut::<Cloud>()
                            .unwrap();
                        state.ammo = (state.ammo + gain).min(cap);
                        battle.kill_wave_actor(j, None);
                    }
                });
            }
        });
    }),
    attack_turn: Some(|battle, i, ability, _| {
        const CLIP: f64 = 2.;
        let p = ability.config::<Params>().unwrap();
        let actor = &battle.actors()[i];
        let state = actor.content().get::<Cloud>().unwrap();
        if p.fire.is_null()
            || state.fire_left > 1e-9
            || state.ammo < num(&p.fire, "spCost", 1.).max(1.)
            || !actor.can_cast_enemy_skill(battle.time(), true)
            || targets(battle, i).is_empty()
        {
            return None;
        }
        let state = battle
            .actor_mut(i)
            .content_mut()
            .get_mut::<Cloud>()
            .unwrap();
        let hits = std::mem::take(&mut state.ammo).floor() as usize;
        state.fire_left = (num(&p.fire, "cooldown", 0.) + CLIP).max(DT);
        let scale = num(&p.fire["bb"], "atk_scale", 1.);
        for _ in 0..hits {
            let choices = targets(battle, i);
            if choices.is_empty() {
                break;
            }
            let j = choices[(battle.rng_draw() * choices.len() as f64) as usize];
            helpers::hurt(
                battle,
                Some(i),
                j,
                battle.actors()[i].attack() * scale,
                DamageType::Phys,
            );
        }
        Some(CLIP)
    }),
    ..Hooks::EMPTY
};
