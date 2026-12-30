//! The bite devours the selected unit and deals zero damage.
use super::*;

const BITE: &str = "Attack_Begin";
const EAT: &str = "Eat";
const DIGEST: f64 = 20.; // seconds to digest a devoured unit

pub(super) fn read(_: AbilityInput<'_>) {}

#[derive(Debug)]
struct Meal {
    card: Option<(usize, u32)>,
    digesting: bool,
}

fn release(b: &mut Battle, i: usize, finished: bool) {
    let now = b.time();
    let meal = b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<Option<Meal>>()
        .take();
    if let Some((j, deployment)) = meal.and_then(|m| m.card)
        && b.actors()[j].deployment() == deployment
    {
        // Only a cast that finishes normally lets the card respawn at once.
        b.actor_mut(j).enable_card_respawn(now, finished);
    }
}

fn immobilize(a: &mut Actor, cast: &'static str) {
    let mut f = Buff::new("ab:digest", Value::Null);
    f.flags = json!({"noMove":true,"noDisplace":true});
    hold_during_cast(a, cast, f);
}

fn bite(b: &mut Battle, i: usize, j: usize, deployment: u32) {
    let target = &b.actors()[j];
    if !target.is_alive() || target.is_hidden() || target.deployment() != deployment {
        return;
    }
    // The bite knocks its target out without a hit. Only an operator
    // card is also barred from respawning. No HP damage or shield hit.
    let operator = target.is_operator();
    b.knock_out(j);
    if !b.actors()[i].is_alive() {
        return;
    }
    let card = (operator
        && b.actors()[j].deployment() == deployment
        && b.actor_mut(j).disable_card_respawn())
    .then_some((j, deployment));
    let a = b.actor_mut(i);
    a.content_mut().insert(Some(Meal {
        card,
        digesting: false,
    }));
    immobilize(a, BITE);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, _| {
        install_status_rejection(b, i, 50, |a, status| {
            a.content()
                .get::<Option<Meal>>()
                .and_then(Option::as_ref)
                .is_some_and(|meal| {
                    matches!(
                        status,
                        Status::Stun | Status::Sleep | Status::Freeze | Status::Levitate
                    ) || (meal.digesting && status == Status::Fear)
                })
        });
    }),
    attack_turn: Some(|b, i, _, _| {
        if any_cast_running(&b.actors()[i]) {
            return None;
        }
        let mut targets = b.enemy_skill_targets(i, 1.);
        helpers::by_hatred_alone(b, &mut targets);
        let j = *targets.first()?;
        let deployment = b.actors()[j].deployment();
        let a = b.actor_mut(i);
        let clip = Cast::Clip(1.5);
        let wind = clip.at(a, 0.8);
        let duration = clip.seconds(a);
        begin_skill(a, BITE, 0., duration);
        on_skill_event(b, i, BITE, wind, move |b| bite(b, i, j, deployment));
        Some(duration)
    }),
    tick: Some(|b, i, _| {
        let a = b.actor_mut(i);
        let digesting = a
            .content()
            .get::<Option<Meal>>()
            .and_then(Option::as_ref)
            .is_some_and(|m| m.digesting);
        let key = if digesting { EAT } else { BITE };
        if !skill_casting(a, key) {
            return;
        }
        tick_skill(a, key, 0.);
        if skill_casting(a, key) {
            return;
        }
        if digesting {
            release(b, i, true);
        } else if let Some(meal) = a
            .content_mut()
            .get_mut::<Option<Meal>>()
            .and_then(Option::as_mut)
        {
            // When a successful bite ends, the enemy starts digesting.
            meal.digesting = true;
            begin_skill(a, EAT, 0., DIGEST);
            immobilize(a, EAT);
        }
    }),
    death: Some(|b, i, _, _| release(b, i, false)),
    ..Hooks::EMPTY
};
