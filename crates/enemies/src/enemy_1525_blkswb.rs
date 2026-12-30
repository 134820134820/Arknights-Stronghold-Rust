use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::unit_content::SkillKind;

const CIRCLES: [&str; 2] = ["CircleAttack", "CircleAttack2"];
const BLINKS: [&str; 2] = ["Blink", "Blink2"];
const CIRCLE_CLIP: f64 = 62. / 30.;
const CIRCLE_ON_ATTACK: [f64; 2] = [19. / 30., 20. / 30.];
const BLINK_DAMAGE_DELAY: f64 = 0.3;

#[derive(Clone, Debug)]
pub(super) struct Params {
    resist: f64,
    penetration: [f64; 2],
    clear_step: f64,
    clear_duration: f64,
    clear_range: f64,
    rebirth: f64,
    ward: f64,
    blink: [family::EnemySkill; 2],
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
        blink: BLINKS.map(|key| input.enemy_skill(key)),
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
    /// The multiple of the clear step whose loss clears next.
    next_clear: f64,
}

impl Mace {
    fn new(form: Form) -> Self {
        Self { form, next_clear: 1. }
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

fn mark_blocker(battle: &mut Battle, source: usize, blocker: usize, scale: f64, strikes: usize) {
    battle.after_effect(BLINK_DAMAGE_DELAY, false, move |b| {
        for _ in 0..strikes {
            let damage = b.actors()[source].attack() * scale;
            helpers::hurt(
                b, Some(source), blocker, damage, DamageType::Phys,
                DamagePath::Melee,
                AttackType::Normal,
            );
        }
    });
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let actor = battle.actor_mut(source);
    let Some(form) = actor.content().get::<Mace>().map(|state| state.form) else {
        return;
    };
    let k = usize::from(form == Form::Second);
    tick_skill(actor, CIRCLES[k], num(&p.circle[k], "initCooldown", 0.));
    for (slot, key) in BLINKS.into_iter().enumerate() {
        let skill = &p.blink[slot].record;
        if !skill.is_null() {
            tick_mode_skill(actor, key, num(skill, "initCooldown", 0.), slot == k, false);
        }
    }
}

fn attack_turn(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let p = ability.config::<Params>()?;
    let actor = &battle.actors()[source];
    let state = actor.content().get::<Mace>()?;
    if state.form == Form::Rebirth {
        return None;
    }
    let form = usize::from(state.form == Form::Second);
    let (skill, key) = (&p.circle[form], CIRCLES[form]);
    let bb = &skill["bb"];
    let radius = num(bb, "range_radius", 0.);
    let circle = !skill.is_null()
        && skill_ready(actor, key)
        && can_cast_skill(actor, battle.time(), key)
        && !battle.enemy_skill_targets(source, radius).is_empty();
    let blink = &p.blink[form];
    if let Some(blocker) = actor.blocker()
        && blink::ready(battle, source, BLINKS[form], blink)
        && (!circle || battle.rng_draw() < 0.5)
    {
        let scale = num(&blink.record["bb"], "atk_scale", 1.);
        mark_blocker(battle, source, blocker, scale, form + 1);
        blink::cast(battle, source, BLINKS[form], &blink.record);
        return Some(0.);
    }
    if !circle {
        return None;
    }
    let scale = num(bb, "atk_scale", 0.);
    let cast = Cast::AttackSpeed { clip: CIRCLE_CLIP, max_scale: Some(1.) };
    let actor = battle.actor_mut(source);
    let seconds = cast.seconds(actor);
    begin_skill(actor, key, num(skill, "cooldown", 0.), seconds);
    let on_attack = cast.at(actor, CIRCLE_ON_ATTACK[form]);
    for strike in 0..=form {
        on_skill_event(battle, source, key, on_attack + strike as f64 * CLIP_FRAME, move |b| {
            let (x, y) = b.actors()[source].position();
            let targets: Vec<_> = helpers::area_allies(b, source, x, y, radius).collect();
            for target in targets {
                let damage = b.actors()[source].attack() * scale;
                helpers::hurt(
                    b, Some(source), target, damage, DamageType::Phys,
                    DamagePath::Melee,
                    AttackType::Normal,
                );
            }
        });
    }
    Some(seconds)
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
    let actor = battle.actor_mut(source);
    let (x, y) = actor.position();
    let lost = 1. - actor.effective_hp_ratio();
    let Some(state) = actor.content_mut().get_mut::<Mace>() else {
        return;
    };
    if state.form != Form::Second || lost >= 1. || lost <= state.next_clear * p.clear_step + 1e-9 {
        return;
    }
    state.next_clear = ((lost + 1e-9) / p.clear_step).floor() + 1.;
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
            let mut dry = Buff::new("ab:maceDry", Value::Null);
            dry.left = p.clear_duration;
            dry.flags = json!({"noSp": true});
            actor.put(dry);
            battle.status(source, target, Status::Disarm, p.clear_duration);
        }
    }
}

// The second form starts with stealth and full HP.
fn finish(actor: &mut Actor, p: &Params) {
    actor.content_mut().insert(Mace::new(Form::Second));
    actor.switch_enemy_mode(1);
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
            .insert(Mace::new(Form::Opening));
        let mut resist = StatusEvent::new(Status::Resist, f64::INFINITY);
        resist.value = Some(p.resist);
        battle.apply_status(Some(source), source, resist);
    }),
    tick: Some(tick),
    tick_hidden: true,
    attack_turn: Some(attack_turn),
    hit_out: Some(|battle, source, target, ability, hit| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let penetration = penetration(battle, source, target, p);
        hit.def_ignore_pct = (hit.def_ignore_pct + penetration).min(1.);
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
