use super::helpers::{circle_aura, elem};
use super::*;
use simcore_engine::engine::{DamageEvent};
use simcore_model::combat::Status;

const PULSE: Cadence = Cadence::delayed(1.);
const DEFAULT_RADIUS: f64 = 1.6;
const PULSE_TAG: &str = "nestPulse";

#[derive(Clone, Copy, Debug)]
pub(super) struct Nest {
    neural_ratio: f64,
    status_resistance: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Nest {
    Nest {
        neural_ratio: input.talent_or("EpDamage.ep_damage_ratio", 0.),
        // Statuses on it last half as long by default. This is separate from the timed Resist status.
        status_resistance: (-input.talent_or("Buff.one_minus_status_resistance", -0.5)).min(1.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    // It never attacks normally and is immune to Sluggish.
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    spawn: Some(spawn),
    tick: Some(tick),
    // The pulse clock keeps advancing while the nest is off the field; pulses due then are skipped.
    tick_hidden: true,
    ..Hooks::EMPTY
};

fn spawn(battle: &mut Battle, enemy: usize, ability: &EnemyAbility) {
    install_status_rejection(battle, enemy, 100, |_, status| status == Status::Sluggish);
    let Some(nest) = ability.config::<Nest>() else {
        return;
    };
    if nest.status_resistance > 0. {
        let mut buff = Buff::new("ab:statusRes", json!({"statusResistance":nest.status_resistance}));
        buff.persist = true;
        battle.actor_mut(enemy).put(buff);
    }
    // The neural rider follows any damage taken from a pulse, even one a shield absorbs.
    if nest.neural_ratio > 0. {
        battle
            .hooks_mut()
            .on_damage_taken
            .from_unit(enemy, 0, false, neural_rider);
    }
}

fn neural_rider(battle: &mut Battle, source: usize, target: usize, damage: &DamageEvent, _: f64) {
    if !damage.tags.contains(&PULSE_TAG) || !battle.actors()[target].is_alive() {
        return;
    }
    let actor = &battle.actors()[source];
    let Some(nest) = actor.enemy_ability().and_then(|a| a.config::<Nest>()) else {
        return;
    };
    let amount = actor.attack() * nest.neural_ratio;
    elem(battle, source, target, amount, "neural");
}

fn tick(battle: &mut Battle, enemy: usize, _: &EnemyAbility) {
    let actor = &battle.actors()[enemy];
    let on = !actor.is_hidden() && !actor.is_born();
    let radius = actor
        .enemy_definition()
        .map(|def| def.range_radius)
        .filter(|&radius| radius > 0.)
        .unwrap_or(DEFAULT_RADIUS);
    let inside = circle_aura(battle, enemy, "nest", on, radius);
    let now = battle.time();
    for target in battle.pulse_targets(enemy, "nest", now, &inside, PULSE) {
        let mut pulse = DamageEvent::classified(
            Some(enemy),
            DamageType::Arts,
            battle.actors()[enemy].attack(),
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        pulse.is_skill = true;
        pulse.no_sp = true;
        pulse.tags = vec!["enemyAbility", PULSE_TAG];
        battle.deal_damage(target, pulse);
    }
}
