use super::helpers::front_guard;
use super::*;
use simcore_model::math::hypot;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("Weakness.damage_resistance", 0.)
}

/// Show is a 3.833333 s animation with no effect: the enemy just stands through it.
const SHOW: &str = "Show";
const SHOW_CLIP: f64 = 115. / 30.;
/// Seconds between Show casts while the shield is on its back.
const SHOW_INTERVAL: f64 = 30.;
/// Seconds between checks of the facing.
const LISTENER: f64 = 0.3;

#[derive(Debug)]
struct Facing {
    direction: f64,
    elapsed: Beat,
    back: bool,
    show: Beat,
    last: (f64, f64),
    move_x: Option<f64>,
}

/// Checked every 0.3 s. With the shield in front, moving against its facing switches the shield to its back;
/// with the shield on its back, moving the way it faces switches it to the front. A switch restarts the mode's
/// timers and ends a Show in progress. Otherwise the enemy turns toward the side with more operators; walking
/// never turns it.
fn listen(battle: &mut Battle, i: usize) {
    let dt = battle.dt();
    let actor = &mut battle.actors_mut()[i];
    let (x, y) = actor.position();
    let facing = actor.content_mut().get_mut::<Facing>().unwrap();
    let (dx, dy) = (x - facing.last.0, y - facing.last.1);
    let moved = hypot(dx, dy);
    if moved > 1e-9 {
        facing.move_x = (dy.abs() / moved <= 0.992).then_some(dx.signum());
        facing.last = (x, y);
    }
    if !facing.elapsed.advance(dt, Cadence::delayed(LISTENER)) {
        return;
    }
    let turn = if facing.back { 1. } else { -1. };
    if facing.move_x.is_some_and(|m| m * turn == facing.direction) {
        facing.back = !facing.back;
        facing.elapsed.reset();
        facing.show.reset();
        interrupt_casts(actor);
        return;
    }
    let col = battle.actors()[i].tile().1;
    let mut balance: i32 = 0;
    for ally in battle.actors() {
        if !ally.is_enemy() && !ally.is_summon() && !ally.is_device() && ally.is_alive() && !ally.is_hidden() {
            balance += (ally.tile().1 - col).signum();
        }
    }
    if balance != 0 {
        battle.actors_mut()[i].content_mut().get_mut::<Facing>().unwrap().direction = f64::from(balance.signum());
    }
}

/// With the shield on its back, it casts Show at fixed intervals counted from the switch, interrupting its
/// current ability. Silence and the skill's cooldown do not matter, but it cannot cast while stunned, frozen or
/// pushed.
fn show(battle: &mut Battle, i: usize) {
    let dt = battle.dt();
    let now = battle.time();
    let actor = battle.actor_mut(i);
    tick_skill(actor, SHOW, 0.);
    let facing = actor.content_mut().get_mut::<Facing>().unwrap();
    if !facing.back {
        return;
    }
    if !facing.show.advance(dt, Cadence::delayed(SHOW_INTERVAL)) {
        return;
    }
    if !actor.can_cast_enemy_skill(now, false) {
        return;
    }
    interrupt_casts(actor);
    let cast = Cast::Clip(SHOW_CLIP);
    begin_skill(actor, SHOW, 0., cast.seconds(actor));
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        let mut buff = Buff::new("ab:unblockable", Value::Null);
        buff.flags = json!({"unblockable": true});
        buff.persist = true;
        actor.put(buff);
        let last = actor.position();
        actor.content_mut().insert(Facing {
            direction: -1.,
            elapsed: Beat::default(),
            back: false,
            show: Beat::default(),
            last,
            move_x: None,
        });
    }),
    tick: Some(|battle, i, _| {
        show(battle, i);
        listen(battle, i);
    }),
    incoming: Some(|battle, i, ability, damage| {
        if let (Some(&cut), Some(facing)) = (
            ability.config::<f64>(),
            battle.actors()[i].content().get::<Facing>(),
        ) {
            front_guard(battle, i, damage, facing.direction, cut);
        }
    }),
    ..Hooks::EMPTY
};
