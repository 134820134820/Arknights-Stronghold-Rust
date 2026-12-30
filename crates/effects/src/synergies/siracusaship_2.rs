use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{DamagePath, AttackType, Battle, Buff, DamageEvent, Flag, StatusEvent};
use simcore_model::combat::{DamageType, Status};
use std::cell::Cell;

const BOND: &str = "siracusaShip";
const STATUSES: [Status; 6] = [
    Status::Stun,
    Status::Fear,
    Status::Attract,
    Status::Cold,
    Status::Palsy,
    Status::Groundbind,
]; // The random draw indexes this list, so the order matters.
const SPEED: &str = "bond:siracusa";
const STEALTH: &str = "bond:siracusa:stealth";

#[derive(Debug)]
struct Assassin {
    chance: f64,
    misses: Cell<u32>,
    grace: f64,
    damage: f64,
    per_layer: f64,
    fear: f64,
}

#[derive(Debug)]
struct StealthEnded(f64);

#[derive(Debug)]
struct Siracusa {
    members: Vec<usize>,
    duration: f64,
    duration_per_layer: f64,
    aspd: f64,
    aspd_per_layer: f64,
    assassin: Option<Assassin>,
    six: Option<Power>,
    /// The earliest next status roll of each member (roster index).
    next_roll: std::collections::HashMap<usize, f64>,
}

#[derive(Clone, Copy, Debug)]
struct Power {
    probability: f64,
    status_duration: f64,
    status_per_layer: f64,
    status_max: f64,
    count: f64,
    damage: f64,
    damage_per_layer: f64,
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Siracusa>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    if !matches!(
        ctx.effect_id,
        "bondeffect_siracusa_2" | "bondeffect_siracusa"
    ) {
        return Err(unsupported("Siracusa effect combination", ctx.effect_id));
    }
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(index, _)| index)
        .collect();
    if members.is_empty() {
        return Ok(());
    }
    let bb = ctx.p;
    let six = meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"]));
    let regulation = ctx.effect_id == "bondeffect_siracusa_2";
    let assassin = (six && !regulation).then(|| Assassin {
        chance: simcore_model::combat::prd_constant(n(&bb["prob"])),
        misses: Cell::new(0),
        grace: n(&bb["end_duration"]),
        damage: n(&bb["base_damage"]),
        per_layer: n(&bb["damage_per_stack"]),
        fear: n(&bb["fear"]),
    });
    effects.seat_state.insert(Siracusa {
        members,
        duration: n(&bb["base_duration"]),
        duration_per_layer: n(&bb["duration_per_stack"]),
        aspd: n(&bb["base_attack_speed"]),
        aspd_per_layer: n(&bb["attack_speed_per_stack"]),
        six: (six && regulation).then(|| Power {
            probability: n(&bb["prob"]),
            status_duration: n(&bb["ab_buff_duration_base"]),
            status_per_layer: n(&bb["ab_buff_duration_per_stack"]),
            status_max: n(&bb["ab_buff_duration_max"]),
            count: number(&bb["abnormal_buff_count_limit"]).unwrap_or(2.),
            damage: n(&bb["damage_value_base"]),
            damage_per_layer: n(&bb["damage_value_per_stack"]),
        }),
        assassin,
        next_roll: Default::default(),
    });
    Ok(())
}

fn end_stealth(battle: &mut Battle, unit: usize) {
    let now = battle.time();
    battle
        .actor_mut(unit)
        .content_mut()
        .insert(StealthEnded(now));
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, false, |b| {
        if !installed::<Siracusa>(b) {
            return;
        }
        b.hooks_mut()
            .on_deploy
            .on(0, false, |b, unit, _| deploy(b, unit));
        b.hooks_mut().on_damage_taken.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_state.get::<Siracusa>().is_some_and(|cfg| cfg.members.contains(&local))
        }), 0, false, roll_regulation_status);
        b.hooks_mut().on_damage_output.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_state.get::<Siracusa>().is_some_and(|cfg| cfg.members.contains(&local))
        }), 0, false, assassinate);
    });
    hooks
        .on_death_context
        .on(0, false, |battle, unit, _, _, _| {
            if battle.actors()[unit]
                .content()
                .get::<StealthEnded>()
                .is_some_and(|end| end.0 == f64::INFINITY)
            {
                end_stealth(battle, unit);
            }
        });
}

pub(super) fn install_timer(b: &mut Battle) {
    let source = b.player_effect_rosters().find_map(|(effects, roster)| {
        let cfg = effects.seat_state.get::<Siracusa>()?;
        Some((cfg.six?, roster.start + cfg.members.first()?))
    });
    if let Some((power, credit)) = source {
        b.schedule_periodic(Cadence::delayed(1.), None, move |b| {
            pulse(b, power, credit);
            true
        });
    }
}

fn roll_regulation_status(b: &mut Battle, target: usize, hit: &DamageEvent, _: f64) {
    let Some(source) = hit.source else { return };
    let Some((effects, index)) = b.owner_effects(source) else {
        return;
    };
    let Some(power) = effects
        .seat_state
        .get::<Siracusa>()
        .filter(|c| c.members.contains(&index))
        .and_then(|c| c.six)
    else {
        return;
    };
    let victim = &b.actors()[target];
    if !victim.alive
        || !victim.is_enemy()
        || matches!(hit.kind, DamageType::Element | DamageType::Elemental)
        || hit.attack_type == AttackType::Addition
        // A hit entirely absorbed by a shield does not trigger the effect.
        || hit.tags.contains(&simcore_engine::engine::CANCELLED)
        || hit.tags.iter().any(|tag| {
            matches!(
                *tag,
                "hpLoss" | "addition" | "dot" | "periodic" | "bond:siracusa"
            )
        })
    {
        return;
    }
    let layers = effects.layers.live(BOND);
    let now = b.time();
    let next = effects
        .seat_state
        .get::<Siracusa>()
        .and_then(|c| c.next_roll.get(&index).copied())
        .unwrap_or(f64::NEG_INFINITY);
    if !status_roll_ready(now, next) {
        return;
    }
    if b.rng_draw() < power.probability {
        // The wait before the next roll starts only when a roll succeeds.
        if let Some((effects, _)) = b.owner_effects_mut(source)
            && let Some(cfg) = effects.seat_state.get_mut::<Siracusa>()
        {
            cfg.next_roll.insert(index, now + STATUS_CREATE_CD);
        }
        let duration = power.status_duration + layers * power.status_per_layer;
        let duration = if power.status_max != 0. {
            duration.min(power.status_max)
        } else {
            duration
        };
        let status = STATUSES[(b.rng_draw() * STATUSES.len() as f64) as usize];
        let event = StatusEvent::abnormal_creator(status, duration);
        b.apply_status(Some(source), target, event);
    }
}

/// The default cooldown between pulses is 0.2 s.
const STATUS_CREATE_CD: f64 = 0.2;

/// A damage event can trigger a pulse once the shared cooldown expires.
fn status_roll_ready(now: f64, next: f64) -> bool {
    now + 1e-9 >= next
}

// One pulse for each qualified enemy, in encounter order.
fn pulse(b: &mut Battle, p: Power, credit: usize) {
    let amount = p.damage + p.damage_per_layer * area_layers(b, BOND);
    if amount <= 0. {
        return;
    }
    for j in 0.. {
        let Some(enemy) = b.actors().get(j) else {
            break;
        };
        if !enemy.is_enemy() || !enemy.alive {
            continue;
        }
        let count = [
            enemy.has_catalogue_status(Status::Stun.key()),
            enemy.flag(Flag::Cold) || enemy.flag(Flag::Freeze),
            enemy.flag(Flag::Fear),
            enemy.flag(Flag::Attract),
            enemy.flag(Flag::Groundbind),
            enemy.has_catalogue_status(Status::Palsy.key()),
        ]
        .into_iter()
        .filter(|&on| on)
        .count();
        if (count as f64) < p.count {
            continue;
        }
        let (x, y) = enemy.position();
        for k in 0.. {
            let Some(candidate) = b.actors().get(k) else {
                break;
            };
            let (dx, dy) = (candidate.x - x, candidate.y - y);
            // The splash compares map positions, without body radii.
            if crate::located_enemy(candidate) && dx * dx + dy * dy <= 1.1 * 1.1 + 1e-9 {
                let mut hit = power_pulse(amount);
                hit.attribute_to(Some(credit));
                hit.tags = vec!["dot", "periodic"];
                hit.can_dodge = false;
                hit.off_target = true;
                hit.tags.push("bond:siracusa");
                b.deal_damage(k, hit);
            }
        }
    }
}

fn deploy(battle: &mut Battle, unit: usize) {
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    let Some(cfg) = effects
        .seat_state
        .get::<Siracusa>()
        .filter(|cfg| cfg.members.contains(&local))
    else {
        return;
    };
    let layers = effects.layers.live(BOND);
    let stealth = cfg.assassin.is_some();
    let duration = cfg.duration + cfg.duration_per_layer * layers;
    if duration > 0. {
        let mut buff = Buff::new(
            SPEED,
            json!({"aspd": cfg.aspd + cfg.aspd_per_layer * layers}),
        );
        buff.left = duration;
        let actor = battle.actor_mut(unit);
        actor.put(buff);
        if stealth {
            actor.content_mut().insert(StealthEnded(f64::INFINITY));
            let mut buff = Buff::new(STEALTH, Value::Null);
            buff.flags = json!({"stealth": true});
            buff.left = duration;
            buff.on_expire = Some(|battle, unit, _| end_stealth(battle, unit));
            actor.put(buff);
        }
    }
}

fn assassinate(battle: &mut Battle, target: usize, event: &mut DamageEvent, _: &mut f64) {
    let Some(unit) = event.source else { return };
    let target_actor = &battle.actors()[target];
    if !target_actor.is_enemy()
        || !target_actor.alive
        || event.kind == DamageType::Element
        || event.attack_type != AttackType::Normal
        || event.tags.iter().any(|tag| {
            matches!(*tag, "dot" | "periodic" | "addition" | "item" | "hpLoss")
                || tag.starts_with("bond:")
        })
    {
        return;
    }
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    let Some(assassin) = effects
        .seat_state
        .get::<Siracusa>()
        .filter(|cfg| cfg.members.contains(&local))
        .and_then(|cfg| cfg.assassin.as_ref())
        .filter(|assassin| assassin.chance > 0.)
    else {
        return;
    };
    let actor = &battle.actors()[unit];
    if !actor.flag(Flag::Stealth)
        && !actor
            .content()
            .get::<StealthEnded>()
            .is_some_and(|end| battle.time() <= end.0 + assassin.grace + 1e-9)
    {
        return;
    }
    let rolls = assassin.misses.get() + 1;
    let chance = (assassin.chance * f64::from(rolls)).min(1.);
    let amount = assassin.damage + assassin.per_layer * effects.layers.live(BOND);
    let fear = assassin.fear;
    let success = battle.rng_draw() < chance;
    if let Some((effects, _)) = battle.owner_effects(unit)
        && let Some(assassin) = effects
            .seat_state
            .get::<Siracusa>()
            .and_then(|cfg| cfg.assassin.as_ref())
    {
        assassin.misses.set(if success { 0 } else { rolls });
    }
    if success {
        if amount > 0. {
            let mut damage = DamageEvent::classified(
                Some(unit), DamageType::True, amount,
                DamagePath::NotApplicable,
                AttackType::Addition,
            );
            damage.can_dodge = false;
            damage.tags.push(SPEED);
            battle.deal_damage(target, damage);
        }
        if battle.actors()[target].alive && fear > 0. {
            battle.status(unit, target, Status::Fear, fear);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Replays the gate of roll_regulation_status for one member: (time, dice hits) -> rolls made.
    fn rolls(hits: &[(f64, bool)]) -> usize {
        let (mut next, mut rolled) = (f64::NEG_INFINITY, 0);
        for &(now, success) in hits {
            if !status_roll_ready(now, next) {
                continue;
            }
            rolled += 1;
            if success {
                next = now + STATUS_CREATE_CD;
            }
        }
        rolled
    }

    // after a status lands the member waits 0.2 s before the next roll.
    #[test]
    fn status_roll_has_a_create_cd() {
        // One attack that hits five enemies in the same tick makes one roll.
        assert_eq!(rolls(&[(1.0, true); 5]), 1);
        assert_eq!(rolls(&[(1.0, true), (1.1, true), (1.2, true), (1.4, true)]), 3);
        // A miss does not start the window.
        assert_eq!(rolls(&[(1.0, false), (1.0, false), (1.0, true), (1.0, true)]), 3);
    }
}

fn power_pulse(amount: f64) -> DamageEvent {
    DamageEvent::classified(
        None,
        DamageType::True,
        amount,
        DamagePath::Melee,
        AttackType::Splash,
    )
}

#[test]
fn power_pulse_classification() {
    let hit = power_pulse(10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::Melee, AttackType::Splash),
    );
}
