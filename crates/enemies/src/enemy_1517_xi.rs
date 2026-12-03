use super::helpers::{area_allies, hurt};
use super::*;
use simcore_model::math::hypot;

const CROSS: usize = 2;
const CLIPS: [f64; 3] = [0., 0., 1.333];

#[derive(Debug)]
pub(super) struct Params {
    skills: [Value; 3],
    rebirth: f64,
    invincible: f64,
    attack: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skills: ["ShieldBurst", "ShieldBurstReborn", "CrossAttack"]
            .map(|key| input.skill(key).clone()),
        rebirth: input.talent_or("reborn.duration", 0.),
        invincible: input.talent_or("reborn.invincible", 0.),
        attack: input.talent_or("reborn.atk", 0.),
    }
}

#[derive(Debug)]
struct Xi {
    left: [f64; 3],
    reborn: bool,
    form2: bool,
}

fn reset(p: &Params) -> [f64; 3] {
    p.skills
        .each_ref()
        .map(|skill| num(skill, "initCooldown", 0.))
}

fn finish(actor: &mut Actor, p: &Params) {
    let state = actor.content_mut().get_mut::<Xi>().unwrap();
    state.form2 = true;
    state.left = reset(p);
    let mut buff = Buff::new("ab:xiReborn", json!({"atkPct": p.attack}));
    buff.persist = true;
    actor.put(buff);
    actor.finish_enemy_rebirth(1.);
    if p.invincible > 0. {
        let mut buff = Buff::new("ab:reborn:inv", Value::Null);
        buff.flags = json!({"invulnerable": true, "untargetable": true});
        buff.left = p.invincible;
        actor.put(buff);
    }
}

fn hit(battle: &mut Battle, i: usize, j: usize, scale: f64) {
    let amount = battle.actors()[i].attack() * scale;
    hurt(battle, Some(i), j, amount, DamageType::Arts);
}

fn cross(battle: &mut Battle, i: usize, center: usize, scale: f64) {
    let (r, c) = battle.actors()[center].tile();
    let targets: Vec<_> = (0..battle.actors().len())
        .filter(|&j| {
            let (y, x) = battle.actors()[j].tile();
            battle.enemy_area_selectable(i, j)
                && (y == r || x == c)
                && (y - r).abs() + (x - c).abs() <= 2
        })
        .collect();
    for j in targets {
        hit(battle, i, j, scale);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        actor.content_mut().insert(Xi {
            left: reset(ability.config::<Params>().unwrap()),
            reborn: false,
            form2: false,
        });
    }),
    prevent_death: Some(|battle, i, ability| {
        let state = battle.actor_mut(i).content_mut().get_mut::<Xi>().unwrap();
        if state.reborn {
            return false;
        }
        state.reborn = true;
        let p = ability.config::<Params>().unwrap();
        battle.actor_mut(i).remove("ab:xiShield");
        start_rebirth(battle, i, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle.actor_mut(i), p);
        }
        true
    }),
    buff_expired: Some(|battle, i, ability, key| {
        let actor = &battle.actors()[i];
        if !actor.is_alive() {
            return;
        }
        let p = ability.config::<Params>().unwrap();
        if key == "ab:reborn" {
            finish(battle.actor_mut(i), p);
        } else if key == "ab:xiShield" {
            let shield = usize::from(actor.content().get::<Xi>().unwrap().form2);
            let bb = &p.skills[shield]["bb"];
            let radius = num(bb, "range_radius", 0.);
            let scale = num(bb, "atk_scale", 0.);
            let (x, y) = actor.position();
            let targets: Vec<_> = area_allies(battle, i, x, y, radius).collect();
            for j in targets {
                hit(battle, i, j, scale);
            }
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, _| {
        for left in &mut battle
            .actor_mut(i)
            .content_mut()
            .get_mut::<Xi>()
            .unwrap()
            .left
        {
            *left -= DT;
        }
    }),
    attack_turn: Some(|battle, i, ability, own| {
        let actor = &battle.actors()[i];
        if !actor.can_cast_enemy_skill(battle.time(), false) {
            return None;
        }
        let state = actor.content().get::<Xi>().unwrap();
        let form2 = state.form2;
        let shield = usize::from(form2);
        let p = ability.config::<Params>().unwrap();
        let (x, y) = actor.position();
        let mut targets: Vec<_> = (0..battle.actors().len())
            .filter(|&j| battle.enemy_can_target(i, j, true))
            .collect();
        let ready = |slot: usize| !p.skills[slot].is_null() && state.left[slot] <= 1e-9;
        let slot = match (!own && ready(shield), !targets.is_empty() && ready(CROSS)) {
            (false, false) => return None,
            (true, false) => shield,
            (false, true) => CROSS,
            (true, true) => {
                let a = num(&p.skills[shield], "priority", 0.);
                let b = num(&p.skills[CROSS], "priority", 0.);
                if a > b || (a == b && battle.rng_draw() < 0.5) {
                    shield
                } else {
                    CROSS
                }
            }
        };
        let clip = CLIPS[slot];
        let skill = &p.skills[slot];
        let bb = &skill["bb"];
        let actor = battle.actor_mut(i);
        actor.content_mut().get_mut::<Xi>().unwrap().left[slot] =
            (num(skill, "cooldown", 0.) + clip).max(DT);
        if slot != CROSS {
            let mut buff = Buff::new("ab:xiShield", Value::Null);
            buff.left = num(bb, "duration", 0.);
            buff.set_absorption(num(bb, "dynamic", 0.));
            actor.put(buff);
        } else {
            targets.sort_by(|&a, &b| {
                let left = &battle.actors()[a];
                let right = &battle.actors()[b];
                let (ax, ay) = left.position();
                let (bx, by) = right.position();
                let (ta, sa) = left.enemy_target_priority();
                let (tb, sb) = right.enemy_target_priority();
                hypot(ax - x, ay - y)
                    .total_cmp(&hypot(bx - x, by - y))
                    .then_with(|| tb.total_cmp(&ta))
                    .then_with(|| sb.cmp(&sa))
            });
            let scale = num(bb, "atk_scale", 1.);
            cross(battle, i, targets[0], scale);
            if form2 && targets.len() > 1 {
                cross(battle, i, *targets.last().unwrap(), scale);
            }
        }
        Some(clip)
    }),
    dealt: Some(|battle, i, j, _, event, _| {
        let actor = &battle.actors()[i];
        if actor.content().get::<Xi>().is_some_and(|x| x.form2) {
            helpers::double_hit(battle, i, j, event.kind, 0.);
        }
    }),
    ..Hooks::EMPTY
};
