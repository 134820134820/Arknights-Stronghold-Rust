use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{DamagePath, AttackType, Battle, Buff, DamageEvent};
use simcore_model::combat::DamageType;
use std::collections::HashMap;

const BOND: &str = "iberiaShip";
const TAG: &str = "bond:iberia";

#[derive(Clone, Debug)]
struct Iberia {
    members: Vec<usize>,
    power: bool,
    duration: f64,
    dot_base: f64,
    dot_per_layer: f64,
    slow_duration: f64,
    slow_per_stack: f64,
    slow_cap: f64,
    probability: f64,
    probability_per_layer: f64,
    radius: f64,
    splash_scale: f64,
}

#[derive(Debug, Default)]
struct Stacks {
    dots: HashMap<usize, Dot>,
    slow: f64,
}

#[derive(Debug)]
struct Dot {
    ready: f64,
    count: usize,
    until: f64,
    cached_attack: f64,
    started: f64,
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Iberia>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    if ctx.effect_id != "bondeffect_iberia" {
        return Err(unsupported("Iberia effect combination", ctx.effect_id));
    }
    let bb = ctx.p;
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(index, _)| index)
        .collect();
    if !members.is_empty() {
        effects.seat_state.insert(Iberia {
            members,
            power: meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"])),
            duration: number(&bb["dot_duration"]).unwrap_or(10.),
            dot_base: n(&bb["dot_atk_scale_base"]),
            dot_per_layer: n(&bb["dot_atk_scale_per_stack"]),
            slow_duration: number(
                &bb["act3autochess_bond_eff_iberia[enemy][speed].speed_duration"],
            )
            .unwrap_or(10.),
            slow_per_stack: number(&bb["act3autochess_bond_eff_iberia[enemy][speed].move_speed"])
                .unwrap_or(-0.04),
            slow_cap: number(&bb["act3autochess_bond_eff_iberia[enemy][speed].max_stack_cnt"])
                .unwrap_or(20.),
            probability: n(&bb["prob_base"]),
            probability_per_layer: n(&bb["prob_per_stack"]),
            radius: number(&bb["range_radius"]).unwrap_or(1.),
            splash_scale: n(&bb["atk_scale"]),
        });
    }
    Ok(())
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    // Core regulation bonds register after unit kits and before the addon bonds.
    hooks.on_effect_setup.on(0, true, |b| {
        if !installed::<Iberia>(b) {
            return;
        }
        // Resolve the splash after dodge and block
        // but before the original hit changes HP.
        // Even a lethal original hit leaves its
        // target available during splash selection.
        b.hooks_mut()
            .on_damage_landing
            .to_actor(|b, i| b.actors()[i].is_enemy(), 0, false, |b, target, damage, _| damaged(b, target, damage));
    });
}

/// Splash hits can apply the damage-over-time stack
/// and slow, but cannot trigger another splash roll.
const SPLASH_KEY: &str = "iberia:splash";

fn damaged(battle: &mut Battle, target: usize, damage: &DamageEvent) {
    let enemy = &battle.actors()[target];
    // Elemental damage, damage over time and splashes can qualify. This bond's own periodic damage does not.
    let is_splash = damage.tags.contains(&SPLASH_KEY);
    if !enemy.is_enemy()
        || !enemy.alive
        || !crate::non_addition_damage(damage)
        || (damage.tags.contains(&TAG) && !is_splash)
    {
        return;
    }
    // Use the living attacker's bonds, cooldown and kill credit. A living summon has no bonds of its own. If
    // the source is dead or there is none, fall back to the original source, which for a summon is its owner.
    let alive = |&i: &usize| battle.actors()[i].alive;
    let original = match damage.source {
        Some(source) => battle.actors()[source].summon_owner(),
        None => damage.credit,
    };
    let Some(owner) = damage.source.filter(alive).or(original.filter(alive)) else {
        return;
    };
    let Some((effects, local)) = battle.owner_effects(owner) else {
        return;
    };
    let Some(cfg) = effects
        .seat_state
        .get::<Iberia>()
        .filter(|cfg| cfg.members.contains(&local))
    else {
        return;
    };
    let power = cfg.power;
    let now = battle.time();
    let attack = battle.actors()[owner].attack();
    let probability = cfg.probability + cfg.probability_per_layer * effects.layers.live(BOND);
    let (duration, slow_duration, slow_cap, slow_per_stack) = (
        cfg.duration,
        cfg.slow_duration,
        cfg.slow_cap,
        cfg.slow_per_stack,
    );
    let (radius, amount) = (cfg.radius, cfg.splash_scale * attack);
    let enemy = battle.actor_mut(target);
    let stacks = enemy.content_mut().get_or_default::<Stacks>();
    // The cooldown, cap and clock belong to each attacker. Only the speed penalty is shared across
    // attackers.
    let dot = stacks.dots.entry(owner).or_insert(Dot {
        ready: now,
        count: 0,
        until: now,
        cached_attack: 0.,
        started: now,
    });
    if now + 1e-9 < dot.ready {
        return;
    }
    let start = dot.count == 0 || now > dot.until + 1e-9;
    if start {
        dot.count = 0;
        dot.cached_attack = 0.;
        dot.started = now;
    }
    dot.ready = now + 0.2;
    dot.count = (dot.count + 1).min(10);
    dot.until = now + duration;
    let riders = riders(power, !is_splash, probability, &mut || battle.rng_draw());
    if riders.slow {
        let (buffs, state) = battle.actor_mut(target).buffs_and_content_mut();
        let stacks = state.get_or_default::<Stacks>();
        // The shared STACK buff clears every layer on expiry or removal.
        if !buffs.iter().any(|buff| buff.key == "bond:iberia:slow") {
            stacks.slow = 0.;
        }
        stacks.slow = (stacks.slow + 1.).min(slow_cap);
        let mut slow = Buff::new(
            "bond:iberia:slow",
            json!({"moveMul": (1. + slow_per_stack * stacks.slow).max(0.)}),
        );
        slow.left = slow_duration;
        battle.actor_mut(target).put(slow);
    }
    if riders.splash && amount > 0. {
        let center = &battle.actors()[target];
        let candidates: Vec<_> = battle
            .actors()
            .iter()
            .enumerate()
            .filter(|&(_, other)| {
                let dx = other.x - center.x;
                let dy = other.y - center.y;
                // The splash compares map positions, without body radii.
                crate::foe_aoe_candidate(other) && dx * dx + dy * dy <= radius * radius + 1e-9
            })
            .map(|(i, _)| i)
            .collect();
        let draw = battle.rng_draw();
        if let Some(i) = pick_splash_target(&candidates, target, draw) {
            // The splash deals Arts damage and cannot trigger another splash roll.
            let mut splash = ship_splash(owner, amount);
            splash.off_target = true;
            splash.tags.extend([TAG, SPLASH_KEY]);
            battle.deal_damage(i, splash);
        }
    }
    if start {
        battle.schedule_periodic(Cadence::delayed(1.), Some(target), move |battle| {
            dot_tick(battle, target, owner, now)
        });
    }
}

#[derive(Debug, PartialEq)]
struct Riders {
    slow: bool,
    splash: bool,
}

/// Every qualifying hit adds a periodic damage stack.
/// At the six-member tier it also slows the victim
/// and rolls for splash, even if no other enemy
/// is nearby. Splash hits themselves still add
/// the stack and slow, but consume no random draw.
fn riders(
    power: bool,
    may_splash: bool,
    probability: f64,
    draw: &mut impl FnMut() -> f64,
) -> Riders {
    if !power {
        return Riders {
            slow: false,
            splash: false,
        };
    }
    Riders {
        slow: true,
        splash: may_splash && draw() < probability,
    }
}

fn pick_splash_target(candidates: &[usize], center: usize, draw: f64) -> Option<usize> {
    let picked = *candidates.get((draw * candidates.len() as f64) as usize)?;
    (picked != center).then_some(picked)
}

fn dot_tick(battle: &mut Battle, target: usize, owner: usize, started: f64) -> bool {
    if !battle.actors()[target].alive {
        return false;
    }
    let Some((effects, _)) = battle.owner_effects(owner) else {
        return false;
    };
    let Some(cfg) = effects.seat_state.get::<Iberia>() else {
        return false;
    };
    let power = cfg.power;
    let per_stack = cfg.dot_base + cfg.dot_per_layer * effects.layers.live(BOND);
    let now = battle.time();
    let source = &battle.actors()[owner];
    let live_attack = source.alive.then(|| source.attack());
    let stacks = battle
        .actor_mut(target)
        .content_mut()
        .get_or_default::<Stacks>();
    let Some(dot) = stacks.dots.get_mut(&owner) else {
        return false;
    };
    // A new application after expiry owns a new clock.
    if dot.started != started {
        return false;
    }
    if now > dot.until + 1e-9 {
        stacks.dots.remove(&owner);
        return false;
    }
    let mut scale = per_stack * dot.count as f64;
    if power {
        scale += scale;
    }
    if scale > 0. {
        // The ATK is saved on each pulse while the source is alive. After the source leaves, a pulse needs a
        // saved positive ATK to deal damage.
        if let Some(attack) = live_attack {
            dot.cached_attack = attack;
        } else if dot.cached_attack <= 0. {
            return true;
        }
        let mut hit = DamageEvent::classified(
            live_attack.map(|_| owner),
            DamageType::Arts,
            scale * dot.cached_attack,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        hit.attribute_to(Some(owner));
        hit.no_sp = true;
        hit.tags.extend([TAG, "dot", "periodic"]);
        if live_attack.is_some() {
            battle.deal_skipped_damage(target, hit);
        } else {
            // A pulse without a source still triggers damage modifiers.
            battle.deal_damage(target, hit);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // below 6 distinct members the hit only stacks [dot]: no slow and no splash roll (no rng draw).
    #[test]
    fn slow_and_splash_need_the_power_tier() {
        let mut draws = 0;
        let mut draw = || {
            draws += 1;
            0.0
        };
        assert_eq!(
            riders(false, true, 1.0, &mut draw),
            Riders {
                slow: false,
                splash: false
            }
        );
        assert_eq!(draws, 0);
        let mut draw = || 0.1;
        assert_eq!(
            riders(true, true, 0.2, &mut draw),
            Riders {
                slow: true,
                splash: true
            }
        );
        let mut draw = || 0.3;
        assert_eq!(
            riders(true, true, 0.2, &mut draw),
            Riders {
                slow: true,
                splash: false
            }
        );
    }

    #[test]
    fn splash_is_drawn_from_every_enemy_in_the_radius() {
        let pick = |draw| pick_splash_target(&[4, 7, 9], 7, draw);
        assert_eq!([pick(0.), pick(0.5), pick(0.99)], [Some(4), None, Some(9)]);
        assert_eq!(pick_splash_target(&[7], 7, 0.5), None);
        assert_eq!(pick_splash_target(&[], 7, 0.5), None);
    }
}

fn ship_splash(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Arts,
        amount,
        DamagePath::Ranged,
        AttackType::Splash,
    )
}

#[test]
fn ship_splash_classification() {
    let hit = ship_splash(1, 10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::Ranged, AttackType::Splash),
    );
}
