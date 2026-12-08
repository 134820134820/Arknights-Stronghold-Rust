use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent};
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
    cooldown: HashMap<usize, f64>,
    dot: usize,
    until: f64,
    attack: f64,
    power: bool,
    slow: f64,
    timer: bool,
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
        b.hooks_mut()
            .on_damage_landing
            .on(0, false, |b, target, damage, _| damaged(b, target, damage));
    });
}

/// Splash hits can apply the damage-over-time stack
/// and slow, but cannot trigger another splash roll.
const SPLASH_KEY: &str = "iberia_p_damage";

fn damaged(battle: &mut Battle, target: usize, damage: &DamageEvent) {
    let Some(source) = damage.source else { return };
    let enemy = &battle.actors()[target];
    // Elemental damage, damage over time and splashes
    // can qualify. The simulation excludes this bond's
    // own periodic damage from triggering itself.
    let is_splash = damage.tags.contains(&SPLASH_KEY);
    if !enemy.is_enemy()
        || !enemy.alive
        || !crate::non_addition_damage(damage)
        || (damage.tags.contains(&TAG) && !is_splash)
    {
        return;
    }
    // A living attacker uses its own bonds and cooldown against this enemy.
    // A living summon has no bonds. For a missing or dead attacker,
    // the simulation tries the original source, treating a summon's
    // owner as its original source. A dead member's own delayed hit
    // has no living fallback. Credit goes to the selected source.
    let owner = if battle.actors()[source].alive {
        source
    } else {
        match battle.actors()[source].summon_owner() {
            Some(owner) if owner != source && battle.actors()[owner].alive => owner,
            _ => return,
        }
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
    if stacks
        .cooldown
        .get(&owner)
        .is_some_and(|until| now < *until)
    {
        return;
    }
    stacks.cooldown.insert(owner, now + 0.2); // installIberia per-attacker, per-target cooldown in seconds
    stacks.dot = (stacks.dot + 1).min(10); // Maximum number of damage-over-time stacks on one target.
    stacks.until = now + duration;
    stacks.attack = attack;
    stacks.power = power;
    let riders = riders(power, !is_splash, probability, &mut || battle.rng_draw());
    if riders.slow {
        let stacks = battle
            .actor_mut(target)
            .content_mut()
            .get_or_default::<Stacks>();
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
                crate::foe_aoe_candidate(other) && dx * dx + dy * dy <= radius * radius + 1e-9
            })
            .map(|(i, _)| i)
            .collect();
        if let Some(i) = pick_splash_target(&candidates, target, &mut || battle.rng_draw()) {
            // The splash deals Arts damage and cannot trigger another splash roll.
            let mut splash = DamageEvent::new(Some(owner), DamageType::Arts, amount);
            splash.attack_type = AttackType::Splash;
            splash.tags.extend([TAG, SPLASH_KEY]);
            battle.deal_damage(i, splash);
        }
    }
    let stacks = battle
        .actor_mut(target)
        .content_mut()
        .get_or_default::<Stacks>();
    if !stacks.timer {
        stacks.timer = true;
        // The first source keeps credit. Expiry clears stacks, leaving this clock running.
        battle.every_owned_effect(target, 1., false, move |battle| dot_tick(battle, target, owner));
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
fn riders(power: bool, may_splash: bool, probability: f64, draw: &mut impl FnMut() -> f64) -> Riders {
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

fn pick_splash_target(candidates: &[usize], center: usize, draw: &mut impl FnMut() -> f64) -> Option<usize> {
    pick_with(RANDOM_PICK, candidates, center, draw)
}

fn pick_with(
    mode: RandomPick,
    candidates: &[usize],
    center: usize,
    draw: &mut impl FnMut() -> f64,
) -> Option<usize> {
    let picked = match mode {
        RandomPick::Weighted => {
            // Draw one weight per candidate, even for a single candidate. Lowest
            // weight wins, with actor order breaking ties within each 0.001 bucket.
            let mut best: Option<(f64, usize)> = None;
            for &c in candidates {
                let bucket = (draw() / 0.001).floor();
                if best.is_none_or(|(b, _)| bucket < b) {
                    best = Some((bucket, c));
                }
            }
            best?.1
        }
        RandomPick::Earliest => *candidates.first()?,
    };
    (picked != center).then_some(picked)
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
enum RandomPick {
    Weighted,
    Earliest,
}
const RANDOM_PICK: RandomPick = RandomPick::Earliest;

fn dot_tick(battle: &mut Battle, target: usize, owner: usize) -> bool {
    if !battle.actors()[target].alive {
        return false;
    }
    let Some((effects, _)) = battle.owner_effects(owner) else {
        return false;
    };
    let Some(cfg) = effects.seat_state.get::<Iberia>() else {
        return false;
    };
    let per_stack = cfg.dot_base + cfg.dot_per_layer * effects.layers.live(BOND);
    let now = battle.time();
    let stacks = battle
        .actor_mut(target)
        .content_mut()
        .get_or_default::<Stacks>();
    if stacks.dot == 0 || now > stacks.until + 1e-9 {
        stacks.dot = 0;
        return true;
    }
    let mut scale = per_stack * stacks.dot as f64;
    if stacks.power {
        scale += scale;
    }
    if scale > 0. {
        let mut dot = DamageEvent::new(Some(owner), DamageType::Arts, scale * stacks.attack);
        dot.attack_type = AttackType::Buff;
        dot.tags.extend([TAG, "dot", "periodic"]);
        battle.deal_damage(target, dot);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn splash_keeps_the_earliest_candidate() {
        // Default (null context source): the earliest-born candidate, no draw. Centre 7.
        let mut no_draw = || -> f64 { panic!("the earliest pick draws nothing") };
        assert_eq!(pick_splash_target(&[4, 7, 9], 7, &mut no_draw), Some(4));
        assert_eq!(pick_splash_target(&[7, 9], 7, &mut no_draw), None, "the hit enemy is the earliest");
        assert_eq!(pick_splash_target(&[7], 7, &mut no_draw), None);
        assert_eq!(pick_splash_target(&[], 7, &mut no_draw), None);
    }

    #[test]
    fn weighted_pick_draws_once_per_candidate() {
        let mut draws = 0;
        let mut draw = || {
            draws += 1;
            0.5
        };
        assert_eq!(pick_with(RandomPick::Weighted, &[4, 7, 9], 7, &mut draw), Some(4));
        assert_eq!(draws, 3);
        let mut weights = [0.6, 0.1, 0.4].into_iter();
        assert_eq!(pick_with(RandomPick::Weighted, &[4, 7, 9], 7, &mut || weights.next().unwrap()), None);
        let mut weights = [0.6, 0.5, 0.4].into_iter();
        assert_eq!(pick_with(RandomPick::Weighted, &[4, 7, 9], 7, &mut || weights.next().unwrap()), Some(9));
    }
}
