use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::{math::hypot, unit_content::SkillKind};

const CIRCLE_CLIP: f64 = 62. / 30.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    resist: f64,
    penetration: [f64; 2],
    clear_step: f64,
    clear_duration: f64,
    clear_range: f64,
    rebirth: f64,
    ward: f64,
    blink: [Value; 2],
    circle: [Value; 2],
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let resist = -input.talent_or("Buff.one_minus_status_resistance", -0.5);
    let base_penetration = input.talent_or("DefPenetrate.enemy_blkswb_t_2.def_penetrate", 0.);
    Params {
        resist: if resist > 0. { resist.min(1.) } else { 0.5 },
        penetration: [
            base_penetration,
            input.talent_or(
                "DefPenetrate.enemy_blkswb_t_2[reborn].def_penetrate",
                base_penetration,
            ),
        ],
        clear_step: input.talent_or("ClearSp.hp_ratio", 0.),
        clear_duration: input.talent_or("ClearSp.duration", 0.),
        clear_range: input.talent_or("ClearSp.range_radius", 0.),
        rebirth: input.talent_or("Reborn.duration", 0.),
        ward: input.talent_or("Reborn.invincible", 0.),
        blink: [input.skill("Blink").clone(), input.skill("Blink2").clone()],
        circle: [
            input.skill("CircleAttack").clone(),
            input.skill("CircleAttack2").clone(),
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Opening,
    Rebirth,
    Second,
}

#[derive(Debug)]
struct Mace {
    form: Form,
    next_clear: f64,
    blink: [f64; 2],
    circle: [f64; 2],
}

impl Mace {
    fn new(p: &Params, form: Form) -> Self {
        Self {
            form,
            next_clear: 1.,
            blink: p.blink.each_ref().map(|s| num(s, "initCooldown", 0.)),
            circle: p.circle.each_ref().map(|s| num(s, "initCooldown", 0.)),
        }
    }
}

// DEF penetration applies only against the operator blocking it.
fn penetration(battle: &Battle, source: usize, target: usize, p: &Params) -> f64 {
    let actor = &battle.actors()[source];
    if actor.blocker() != Some(target) {
        return 0.;
    }
    let second_form = actor
        .content()
        .get::<Mace>()
        .is_some_and(|m| m.form == Form::Second);
    p.penetration[usize::from(second_form)]
}

// Distance from point p to the segment ab.
fn segment_distance((px, py): (f64, f64), (ax, ay): (f64, f64), (bx, by): (f64, f64)) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let length_sq = dx * dx + dy * dy;
    let projection = if length_sq > 0. {
        (((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0., 1.)
    } else {
        0.
    };
    hypot(px - (ax + projection * dx), py - (ay + projection * dy))
}

// Blinks forward past its blocker, striking the operators along the path.
fn blink(battle: &mut Battle, source: usize, blocker: usize, skill: &Value) {
    let bb = &skill["bb"];
    let Some(from) = battle.blink_enemy_forward(source, num(bb, "dist", 1.5)) else {
        return;
    };
    let to = battle.actors()[source].position();
    let targets: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|&(i, actor)| {
            i == blocker
                || (battle.enemy_area_selectable(source, i)
                    && segment_distance(actor.position(), from, to) <= 0.5)
        })
        .map(|(i, _)| i)
        .collect();
    for target in targets {
        let damage = battle.actors()[source].attack() * num(bb, "atk_scale", 1.);
        helpers::hurt(battle, Some(source), target, damage, DamageType::Phys);
    }
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let dt = battle.dt();
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let actor = battle.actor_mut(source);
    let blocker = actor.blocker();
    let second = actor.content().get::<Mace>().is_some_and(|state| state.form == Form::Second);
    let allowed = can_cast_skill(actor, now, if second { "Blink2" } else { "Blink" });
    let Some(state) = actor.content_mut().get_mut::<Mace>() else {
        return;
    };
    for clock in state.blink.iter_mut().chain(state.circle.iter_mut()) {
        *clock -= dt;
    }
    let form = usize::from(state.form == Form::Second);
    let skill = &p.blink[form];
    if let Some(blocker) = blocker
        && allowed
        && state.form != Form::Rebirth
        && !skill.is_null()
        && state.blink[form] <= 1e-9
    {
        state.blink[form] = num(skill, "cooldown", 0.).max(CLIP_FRAME);
        blink(battle, source, blocker, skill);
    }
}

fn circle(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let p = ability.config::<Params>()?;
    let actor = &battle.actors()[source];
    let state = actor.content().get::<Mace>()?;
    let form = usize::from(state.form == Form::Second);
    let skill = &p.circle[form];
    let bb = &skill["bb"];
    let radius = num(bb, "range_radius", 0.);
    if skill.is_null()
        || state.circle[form] > 1e-9
        || !can_cast_skill(actor, battle.time(), if form == 1 { "CircleAttack2" } else { "CircleAttack" })
        || battle.enemy_skill_targets(source, radius).is_empty()
    {
        return None;
    }
    let (x, y) = actor.position();
    battle
        .actor_mut(source)
        .content_mut()
        .get_mut::<Mace>()?
        .circle[form] = (num(skill, "cooldown", 0.) + CIRCLE_CLIP).max(CLIP_FRAME);
    let targets: Vec<_> = helpers::area_allies(battle, source, x, y, radius).collect();
    for target in targets {
        let damage = battle.actors()[source].attack() * num(bb, "atk_scale", 0.);
        helpers::hurt(battle, Some(source), target, damage, DamageType::Phys);
    }
    Some(CIRCLE_CLIP)
}

// Each HP threshold crossed sends out a separate wave.
fn clear_skill_points(
    battle: &mut Battle,
    source: usize,
    ability: &EnemyAbility,
    _: &DamageEvent,
    _: f64,
) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    if p.clear_step <= 0. {
        return;
    }
    // One hit can cross several thresholds; the bound only guards the loop.
    for _ in 0..64 {
        let actor = battle.actor_mut(source);
        if !actor.is_alive() {
            break;
        }
        let (x, y) = actor.position();
        let ratio = actor.effective_hp_ratio();
        let Some(state) = actor.content_mut().get_mut::<Mace>() else {
            break;
        };
        let threshold = state.next_clear - p.clear_step;
        if state.form != Form::Second
            || threshold <= 1e-9
            || ratio > threshold + 1e-9
            || threshold == state.next_clear
        {
            break;
        }
        state.next_clear = threshold;
        let targets: Vec<_> = helpers::area_allies(battle, source, x, y, p.clear_range).collect();
        for target in targets {
            let actor = battle.actor_mut(target);
            if !actor.active
                && actor
                    .skill_definition()
                    .is_some_and(|s| s.kind != SkillKind::Passive)
                && actor.current_sp_cost().is_some_and(|cost| cost > 0.)
            {
                actor.clear_skill_points();
            }
            if p.clear_duration > 0. {
                battle.status(source, target, Status::Disarm, p.clear_duration);
            }
        }
    }
}

// The second form starts with stealth and full HP.
fn finish(actor: &mut Actor, p: &Params) {
    actor.content_mut().insert(Mace::new(p, Form::Second));
    actor.switch_enemy_mode(1); // reborn
    let mut stealth = Buff::new("ab:stealth", Value::Null);
    stealth.persist = true;
    stealth.flags = json!({"stealth": true});
    actor.put(stealth);
    actor.finish_enemy_rebirth(1.);
    if p.ward > 0. {
        let mut ward = Buff::new("ab:reborn:inv", Value::Null);
        ward.left = p.ward;
        ward.flags = json!({"invulnerable": true});
        actor.put(ward);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        battle
            .actor_mut(source)
            .content_mut()
            .insert(Mace::new(p, Form::Opening));
        let mut resist = StatusEvent::new(Status::Resist, f64::INFINITY);
        resist.value = Some(p.resist);
        battle.apply_status(Some(source), source, resist);
    }),
    tick: Some(tick),
    tick_hidden: true,
    attack_turn: Some(circle),
    hit_out: Some(|battle, source, target, ability, hit| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let penetration = penetration(battle, source, target, p);
        if hit.is_attack && penetration > 0. {
            hit.def_ignore_pct = (hit.def_ignore_pct + penetration).min(1.);
        }
    }),
    dealt: Some(|battle, source, target, ability, hit, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        if battle.actors()[source]
            .content()
            .get::<Mace>()
            .is_some_and(|m| m.form == Form::Second)
        {
            let penetration = penetration(battle, source, target, p);
            helpers::double_hit(battle, source, target, hit.kind, penetration);
        }
    }),
    taken: Some(clear_skill_points),
    prevent_death: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return false;
        };
        let Some(state) = battle.actor_mut(source).content_mut().get_mut::<Mace>() else {
            return false;
        };
        if state.form != Form::Opening {
            return false;
        }
        state.form = Form::Rebirth;
        start_rebirth(battle, source, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle.actor_mut(source), p);
        }
        true
    }),
    buff_expired: Some(|battle, source, ability, key| {
        if key == "ab:reborn"
            && battle.actors()[source].is_alive()
            && let Some(p) = ability.config::<Params>()
        {
            finish(battle.actor_mut(source), p);
        }
    }),
    ..Hooks::EMPTY
};
