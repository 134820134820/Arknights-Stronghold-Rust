use super::helpers::hurt;
use super::*;

const DRIFT: usize = 0;
const STORM: usize = 1;
const KEYS: [&str; 2] = ["DriftSand", "SandStorm"];
const CLIPS: [f64; 2] = [70. / 30., 40. / 30.];
const ON_ATTACK: [f64; 2] = [59. / 30., 20. / 30.];
const STORM_LIFETIME: u32 = 15;
const MARK: &str = "Mark";
const MARK_INITIAL: f64 = 1.;
const MARK_COOLDOWN: f64 = 9999.;
const MARK_CLIP: f64 = 70. / 30.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    skills: [Value; 2],
    shield: f64,
    defense: f64,
    threshold: f64,
    damage_scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skills: KEYS.map(|key| input.skill(key).clone()),
        shield: input.talent_or("shield.dynamic", 0.),
        defense: input.talent_or("defup.def", 0.),
        threshold: input.talent_or("enrage.hp_ratio", 0.5),
        damage_scale: input.talent_or("enrage.damage_scale", 1.),
    }
}

fn drift_sand(b: &mut Battle, i: usize, (x, y): (f64, f64), damage: f64) {
    let struck: Vec<_> = (0..b.actors().len())
        .filter(|&j| {
            let ally = &b.actors()[j];
            (ally.overlaps_box(x, y, 3.5, 0.5) || ally.overlaps_box(x, y, 0.5, 3.5)) && b.enemy_area_selectable(i, j)
        })
        .collect();
    for ally in struck {
        hurt(b, Some(i), ally, damage, DamageType::Phys, DamagePath::NotApplicable, AttackType::Splash);
    }
}

/// The second spell hits the same nine tiles immediately and once per second for its duration.
fn sand_storm(b: &mut Battle, i: usize, (x, y): (f64, f64), bb: &Value) {
    let (damage, attack, duration) = (num(bb, "damage", 0.), num(bb, "atk", 0.), num(bb, "duration", 0.));
    for second in 0..STORM_LIFETIME {
        b.after_effect(f64::from(second), false, move |b| {
            let struck: Vec<_> = (0..b.actors().len())
                .filter(|&j| b.actors()[j].overlaps_box(x, y, 1.5, 1.5) && b.enemy_area_selectable(i, j))
                .collect();
            for ally in struck {
                let mut hit = DamageEvent::classified(
                    Some(i), DamageType::Arts, damage,
                    DamagePath::NotApplicable,
                    AttackType::Normal,
                );
                hit.tags = vec!["enemyAbility", "sandStorm"];
                b.deal_damage(ally, hit);
                let target = b.actor_mut(ally);
                const DEBUFF: &str = "ab:sandStorm";
                if target.is_alive() && target.buff(DEBUFF).is_none() {
                    let mut debuff = Buff::new(DEBUFF, json!({"atkMul": helpers::final_scaler(attack)}));
                    debuff.left = duration;
                    target.put(debuff);
                }
            }
        });
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        install_status_rejection(battle, i, 100, |_, status| status == Status::Sleep);
        helpers::low_hp_buff(battle, i, params.threshold, "dmgDealtMul", params.damage_scale);
        let actor = battle.actor_mut(i);
        if params.shield > 0. {
            for key in ["ab:sandShieldA", "ab:sandShieldB"] {
                actor.put(helpers::arts_shield(key, Value::Null, params.shield));
            }
            actor.put(helpers::arts_shield("ab:sandDef", json!({"defFlat": params.defense}), params.shield));
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let Some(params) = ability.config::<Params>() else { return };
        let actor = battle.actor_mut(i);
        tick_skill(actor, MARK, MARK_INITIAL);
        // The sand shield used up switches it to its other mode for good
        if !actor.buffs().iter().any(|buff| buff.key == "ab:sandDef") {
            actor.switch_enemy_mode(1);
        }
        for (key, skill) in KEYS.into_iter().zip(&params.skills) {
            tick_skill(actor, key, num(skill, "initCooldown", 0.));
        }
    }),
    attack_turn: Some(|battle, i, ability, _| {
        let params = ability.config::<Params>()?;
        let actor = &battle.actors()[i];
        if !actor.can_cast_enemy_skill(battle.time(), false) {
            return None;
        }
        let now = battle.time();
        // Mark (priority 1) goes before DriftSand and SandStorm (priority 0) once, on a ready attack with a target
        // on the field. It takes that attack and deals no damage.
        if skill_ready(actor, MARK)
            && can_cast_skill(actor, now, MARK)
            && (0..battle.actors().len()).any(|j| battle.enemy_can_target(i, j, true))
        {
            let e = battle.actor_mut(i);
            let seconds = Cast::Clip(MARK_CLIP).seconds(e);
            begin_skill(e, MARK, MARK_COOLDOWN, seconds);
            return Some(seconds);
        }
        let ready = |slot: usize| {
            !params.skills[slot].is_null()
                && skill_ready(actor, KEYS[slot])
                && can_cast_skill(actor, now, KEYS[slot])
        };
        let drift = ready(DRIFT);
        let storm = ready(STORM);
        if !drift && !storm {
            return None;
        }
        let targets: Vec<_> = (0..battle.actors().len())
            .filter(|&j| battle.enemy_can_target(i, j, true))
            .collect();
        if targets.is_empty() {
            return None;
        }
        let slot = match (drift, storm) {
            (true, true) => {
                let drift_priority = num(&params.skills[DRIFT], "priority", 0.);
                let storm_priority = num(&params.skills[STORM], "priority", 0.);
                if drift_priority > storm_priority
                    || (drift_priority == storm_priority && battle.rng_draw() < 0.5)
                {
                    DRIFT
                } else {
                    STORM
                }
            }
            (true, false) => DRIFT,
            _ => STORM,
        };
        let target = targets.into_iter().min_by(|&a, &b| {
            let a = &battle.actors()[a];
            let b = &battle.actors()[b];
            let hp = a.max_hp().total_cmp(&b.max_hp());
            let (ta, sa) = a.enemy_target_priority();
            let (tb, sb) = b.enemy_target_priority();
            (if slot == DRIFT { hp.reverse() } else { hp })
                .then_with(|| tb.total_cmp(&ta))
                .then_with(|| sb.cmp(&sa))
        })?;
        let skill = &params.skills[slot];
        let bb = skill["bb"].clone();
        let key = KEYS[slot];
        let cast = Cast::Clip(CLIPS[slot]);
        let aimed = battle.actors()[target].position();
        let actor = battle.actor_mut(i);
        let seconds = cast.seconds(actor);
        begin_skill(actor, key, num(skill, "cooldown", 0.), seconds);
        on_skill_event(battle, i, key, cast.at(&battle.actors()[i], ON_ATTACK[slot]), move |b| {
            let actor = &b.actors()[target];
            let at = if actor.is_alive() { actor.position() } else { aimed };
            if slot == DRIFT {
                drift_sand(b, i, at, num(&bb, "damage", 0.));
            } else {
                sand_storm(b, i, at, &bb);
            }
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
