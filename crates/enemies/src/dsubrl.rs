use super::helpers::{area_allies, elem};
use super::*;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::Status;

const PULSE_INTERVAL: f64 = 1.;
const DEFAULT_RADIUS: f64 = 1.6; // used when the enemy has no range radius
const PULSE_TAG: &str = "nestPulse";

#[derive(Clone, Copy, Debug)]
pub(super) struct Nest {
    neural_ratio: f64,
    status_resistance: f64,
}

#[derive(Debug, Default)]
struct PulseClock(f64);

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
            .on_owned(enemy, 0, false, neural_rider);
    }
}

fn neural_rider(battle: &mut Battle, target: usize, damage: &DamageEvent, _: f64) {
    let Some(source) = damage.source.filter(|&i| Some(i) == battle.hook_owner()) else {
        return;
    };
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
    let dt = battle.dt();
    let actor = battle.actor_mut(enemy);
    let clock = &mut actor.content_mut().get_or_default::<PulseClock>().0;
    *clock += dt;
    if *clock < PULSE_INTERVAL - 1e-9 {
        return;
    }
    *clock -= PULSE_INTERVAL;
    if actor.is_hidden() || actor.is_born() {
        return;
    }
    let (x, y) = actor.position();
    let radius = actor
        .enemy_definition()
        .map(|def| def.range_radius)
        .filter(|&radius| radius > 0.)
        .unwrap_or(DEFAULT_RADIUS);
    let targets: Vec<_> = area_allies(battle, enemy, x, y, radius).collect();
    // The pulse can be dodged; its tag lets the neural rider recognize it.
    for target in targets {
        let mut pulse = DamageEvent::new(
            Some(enemy),
            DamageType::Arts,
            battle.actors()[enemy].attack(),
        );
        pulse.is_skill = true;
        pulse.tags = vec!["enemyAbility", PULSE_TAG];
        battle.deal_damage(target, pulse);
    }
}
