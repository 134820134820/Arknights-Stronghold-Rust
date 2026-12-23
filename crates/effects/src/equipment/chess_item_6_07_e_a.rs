// Shared by the accelerator and the fused crossbow.
use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent};
use simcore_model::combat::DamageType;

#[derive(Debug)]
struct Accelerator {
    unit: usize,
    key: String,
    step: f64,
    count: usize,
    cap: usize,
    splash: bool,
    probability: f64,
    scale: f64,
    radius: f64,
    cooldown: f64,
    ready: f64,
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let step = n(&p["attack_speed"]);
    let splash = n(&p["have_splash_damage"]) != 0.0;
    if step != 0.0 || splash {
        effects.add_seat_hook(Accelerator {
            unit: i,
            key: format!("{tag}:kine"),
            step,
            count: 0,
            cap: number(&p["layer_max"]).unwrap_or(60.0).floor().max(1.0) as usize,
            splash,
            probability: n(&p["prob"]),
            scale: number(&p["atk_scale"]).unwrap_or(1.0),
            radius: number(&p["range_radius"]).unwrap_or(1.5),
            cooldown: number(&p["splash_cd"]).unwrap_or(0.5),
            ready: f64::NEG_INFINITY,
        });
    }
}

fn chance(battle: &mut Battle, probability: f64) -> bool {
    probability > 0.0 && (probability >= 1.0 || battle.rng_draw() < probability)
}

fn grow(battle: &mut Battle, unit: usize, seat: usize, index: usize) {
    let effect = &mut battle
        .field_effects_mut(seat)
        .seat_hooks_mut::<Accelerator>()[index];
    if effect.step == 0.0 || effect.count >= effect.cap {
        return;
    }
    effect.count += 1;
    let mut buff = Buff::new(
        &effect.key,
        json!({"aspd": effect.step * effect.count as f64}),
    );
    buff.persist = true;
    battle.actor_mut(unit).put(buff);
}

fn burst(battle: &mut Battle, unit: usize, seat: usize, index: usize) {
    let now = battle.time();
    let effect = &battle.field_effects(seat).seat_hooks::<Accelerator>()[index];
    if !effect.splash || now < effect.ready {
        return;
    }
    let (probability, cooldown, radius, scale) = (
        effect.probability,
        effect.cooldown,
        effect.radius,
        effect.scale,
    );
    if !chance(battle, probability) {
        return;
    }
    battle
        .field_effects_mut(seat)
        .seat_hooks_mut::<Accelerator>()[index]
        .ready = now + cooldown;
    let candidates = battle.unsorted_range_targets(unit);
    if candidates.is_empty() {
        return;
    }
    let chosen = candidates[(battle.rng_draw() * candidates.len() as f64).floor() as usize];
    let (x, y) = battle.actors()[chosen].position();
    let targets: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, actor)| crate::foe_aoe_candidate(actor) && actor.body_near(x, y, radius))
        .map(|(i, _)| i)
        .collect();
    let amount = battle.actors()[unit].s.atk * scale;
    for target in targets {
        if battle.actors()[target].alive {
            let mut damage = DamageEvent::new(Some(unit), DamageType::Phys, amount);
            damage.attack_type = AttackType::Splash;
            damage.off_target = true;
            damage.tags = vec!["item", "item:kine"];
            battle.deal_damage(target, damage);
        }
    }
}

fn count_action(battle: &mut Battle, unit: usize) {
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    let count = effects.seat_hooks::<Accelerator>().len();
    let seat = battle.field_slot(unit);
    for index in 0..count {
        let effect = &battle.field_effects(seat).seat_hooks::<Accelerator>()[index];
        if effect.unit == local {
            if effect.count >= effect.cap {
                burst(battle, unit, seat, index);
            } else {
                grow(battle, unit, seat, index);
            }
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    // Counts when a skill starts, and only if the skill itself is a heal. Heals that replace an attack
    // are already counted by on_attack, as are attacks in a healing mode.
    hooks.on_skill_open.on(0, false, |battle, unit, skill| {
        if crate::cast_succeeds(skill)
            && skill.replacement.is_none()
            && simcore_model::heal_flight::skill(&skill.id).is_some()
        {
            count_action(battle, unit);
        }
    });
    hooks.on_attack.on(0, false, |battle, unit, _, _, _| {
        // The chain heal goes out through ally_attack. The
        // projectile launch belongs to the cast counted above.
        let actor = &battle.actors()[unit];
        if actor.active
            && let Some(skill) = actor.skill_definition()
            && skill.spell.iter().any(|action| {
                matches!(
                    action,
                    simcore_model::unit_content::SkillStart::ChainRecovery { .. }
                )
            })
        {
            return;
        }
        count_action(battle, unit);
    });
}
