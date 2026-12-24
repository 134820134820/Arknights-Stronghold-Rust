use super::helpers::{area_allies_in_cross, hurt};
use super::*;
use simcore_engine::engine::EnemyShotTarget;
#[derive(Clone, Debug)]
pub(super) struct Params {
    skill: Value,
    rage: Value,
    charge: bool,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let charge = input.key == "enemy_1513_dekght";
    Params {
        skill: input
            .skill(if charge {
                "ChargeAttack"
            } else {
                "TripleAttack"
            })
            .clone(),
        charge,
        rage: json!({"atkPct":input.talent_or("triggerrage.atk",0.),"aspd":input.talent_or("triggerrage.attack_speed",0.),"movePct":input.talent_or("triggerrage.move_speed",0.)}),
    }
}
// ChargeAttack aims at the blocker's tile and fails if the knight is stunned at resolution.
fn cast_charge(battle: &mut Battle, source: usize, skill: &Value) -> Option<f64> {
    let target = battle.actors()[source].blocker()?;
    if !battle.actors()[target].is_alive() {
        return None;
    }
    let center = battle.actors()[target].tile();
    let bb = &skill["bb"];
    let duration = num(bb, "duration", 0.);
    let scale = num(bb, "dekght[aoe].atk_scale", num(bb, "atk_scale", 1.));
    let actor = battle.actor_mut(source);
    // The charge lasts `duration` (4 s).
    begin_skill(actor, "ChargeAttack", num(skill, "cooldown", 0.), Cast::Specified(duration).seconds(actor));
    // The main attack's cooldown restarts when the charge ends.
    reset_main_attack_at_cast_end(actor, "ChargeAttack", true);
    let mut buff = Buff::new("ab:charging", Value::Null);
    buff.flags = json!({"disarm": true});
    buff.left = duration;
    actor.put(buff);
    // The charge ends with a 2.133 s closing animation that strikes 1.1 s in: 4 - 2.133 + 1.1 = 2.967 s
    // into the cast.
    on_skill_event(battle, source, "ChargeAttack", duration - 64. / 30. + 33. / 30., move |b| {
        let targets: Vec<_> = area_allies_in_cross(b, source, center).collect();
        for target in targets {
            let amount = b.actors()[source].attack() * scale;
            hurt(b, Some(source), target, amount, DamageType::Phys);
        }
    });
    Some(0.)
}

/// The knight's one skill: a charge (dekght) or a triple strike (dekght_2).
fn skill_key(p: &Params) -> &'static str {
    if p.charge { "ChargeAttack" } else { "TripleAttack" }
}

pub(super) const HOOKS: Hooks = Hooks {
    companion_death: Some(|b, i, j, a, _reason| {
        if i != j
            && b.actors()[j].key().contains("enemy_1513_dekght")
            && !b.actors()[i]
                .buffs()
                .iter()
                .any(|buff| buff.key == "ab:rage")
        {
            let mut buff = Buff::new("ab:rage", a.config::<Params>().unwrap().rage.clone());
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
    }),
    attack_profile: Some(|_, ability| EnemyAttackProfile {
        max_targets: ability.config::<Params>().filter(|p| !p.charge).map(|_| 2),
        ..Default::default()
    }),
    // The melee knight adds the cross area around its target to each ordinary hit.
    prepare_strike: Some(|battle, source, ability, targets, _| {
        if let Some(&target) = targets.first()
            && ability.config::<Params>().is_some_and(|p| p.charge)
        {
            for i in area_allies_in_cross(battle, source, battle.actors()[target].tile()) {
                if !targets.contains(&i) {
                    targets.push(i);
                }
            }
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        tick_skill(b.actor_mut(i), skill_key(p), num(&p.skill, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, a, own_only| {
        const CLIP: f64 = 50. / 30.;
        const ON_ATTACK: f64 = 1.; // seconds into the cast
        const SHELL_SPEED: f64 = 10.;
        let p = a.config::<Params>()?;
        let skill = &p.skill;
        let e = &b.actors()[i];
        if skill.is_null()
            || !skill_timer_out(e, skill_key(p), num(skill, "initCooldown", 0.))
            || !can_cast_skill(e, b.time(), skill_key(p))
        {
            return None;
        }
        if p.charge {
            return (!own_only).then(|| cast_charge(b, i, skill)).flatten();
        }
        let range = e.enemy_definition()?.range_radius;
        let targets = b.enemy_skill_targets(i, if range == 0. { 2.5 } else { range });
        if targets.is_empty() {
            return None;
        }
        // TripleAttack: 1 s into the 1.667 s clip, which speeds up with attack speed but never slows below normal, the
        // knight throws a shell at each of up to three targets. A hit unit takes `atk_scale` Arts damage `interval`
        // seconds later, along with the allies in the cross around it, if the knight still lives and the unit has not
        // left the field.
        let e = b.actor_mut(i);
        let cast = Cast::AttackSpeed { clip: CLIP, max_scale: Some(1.) };
        let seconds = cast.seconds(e);
        begin_skill(e, "TripleAttack", num(skill, "cooldown", 0.), seconds);
        let delay = num(&skill["bb"], "dekght_2[aoe].interval", 0.);
        let scale = num(&skill["bb"], "dekght_2[aoe].atk_scale", 1.);
        let targets: Vec<_> = targets.into_iter().take(3).collect();
        on_skill_event(b, i, "TripleAttack", cast.at(&b.actors()[i], ON_ATTACK), move |b| {
            for &target in &targets {
                b.enemy_projectile(i, EnemyShotTarget::Homing(target), SHELL_SPEED, false, move |b, hit, _, _| {
                    let Some(target) = hit.filter(|&j| b.actors()[j].is_alive()) else {
                        return;
                    };
                    let deployment = b.actors()[target].deployment();
                    b.after_effect(delay, false, move |b| {
                        let t = &b.actors()[target];
                        if !b.actors()[i].is_alive() || !t.is_alive() || t.deployment() != deployment {
                            return;
                        }
                        let area: Vec<_> = area_allies_in_cross(b, i, t.tile()).filter(|&j| j != target).collect();
                        for j in std::iter::once(target).chain(area) {
                            if b.actors()[j].is_alive() {
                                hurt(b, Some(i), j, b.actors()[i].attack() * scale, DamageType::Arts);
                            }
                        }
                    });
                });
            }
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
