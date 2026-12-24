use super::*;
use simcore_model::combat::Status;

#[derive(Clone, Debug)]
pub(super) struct Params {
    shots: f64,
    gap: f64,
    pause: f64,
    blast: f64,
    cold: f64,
}

const BEGIN: f64 = 0.6;
const LOOP: f64 = 1.0;
const END: f64 = 8. / 30.;

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let shots = input.talent_or("Boom.attack@times", 3.).max(1.);
    Params {
        shots,
        // The three sprays land 0.6, 1.6 and 2.6 seconds
        // after casting starts. The simulation assumes
        // the ending animation follows the last spray
        // immediately. The cast ends around 2.87
        // seconds, then the attacker is disarmed for
        // three seconds before it can begin another cast.
        gap: LOOP,
        pause: END + input.talent_or("Boom.attack@attack_cd", 3.) + BEGIN - LOOP,
        blast: input.talent_or("Boom.atk_scale", 1.),
        cold: input.talent_or("Boom.freeze", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    after_attack: Some(after_attack),
    tick: Some(tick),
    death: Some(death),
    ..Hooks::EMPTY
};

#[derive(Debug, Default)]
struct Spray {
    shot: f64,
    fired: bool,
}

fn after_attack(battle: &mut Battle, i: usize, ability: &EnemyAbility, _: &[(usize, u32)]) {
    let spray = battle.actor_mut(i).content_mut().get_or_default::<Spray>();
    spray.shot = (spray.shot + 1.) % ability.config::<Params>().unwrap().shots;
    spray.fired = true;
}

fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let &Params { gap, pause, .. } = ability.config().unwrap();
    let now = battle.time();
    let actor = battle.actor_mut(i);
    let spray = actor.content_mut().get_or_default::<Spray>();
    if std::mem::take(&mut spray.fired) {
        let between_shots = spray.shot != 0.;
        actor.set_attack_timing(
            if between_shots { gap } else { pause + gap },
            between_shots.then_some(now + gap),
        );
    }
}

fn death(battle: &mut Battle, i: usize, ability: &EnemyAbility, _: Option<usize>) {
    let &Params { blast, cold, .. } = ability.config().unwrap();
    let source = &battle.actors()[i];
    if source.flag(Flag::Silence) {
        return;
    }
    let (x, y) = source.position();
    let amount = source.attack() * blast;
    let targets: Vec<_> = helpers::area_allies(battle, i, x, y, 1.55).collect();
    for j in targets {
        helpers::hurt(battle, Some(i), j, amount, DamageType::Arts);
        if cold > 0. {
            battle.status(i, j, Status::Cold, cold);
        }
    }
}
