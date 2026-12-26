// The barrel's attack and aura.
use super::*;
use std::cell::Cell;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, Value) {
    (
        a.talent_or("1.move_speed", 1.),
        a.skill("BlockedBoom")["bb"].clone(),
    )
}
#[derive(Debug)]
struct Spent;
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, a| {
        let e = battle.actor_mut(i);
        let mut f = Buff::new(
            "ab:barrel",
            json!({"moveMul":a.config::<(f64,Value)>().unwrap().0}),
        );
        f.persist = true;
        e.put(f);
    }),
    // The barrel opens at triple movement speed and cannot attack. Its first
    // block permanently switches it to combat mode, even while silenced.
    // The speed bonus ends immediately, whether or not the blocking explosion occurs.
    blocked: Some(|b, i, _, _| {
        b.actor_mut(i).remove("ab:barrel");
    }),
    hit_out: Some(|b, i, _, ability, event| {
        let actor = &b.actors()[i];
        if event.is_attack
            && !actor.flag(Flag::Silence)
            && actor.content().get::<Spent>().is_none()
            && let Some((_, params)) = ability.config::<(f64, Value)>()
        {
            event.amount *= num(params, "blockee_atk_scale", 1.);
        }
    }),
    after_attack: Some(|b, i, a, _| {
        let e = b.actor_mut(i);
        // The first blow is thrown at 0.7 s of its clip and starts the second mode's cooldown in full; the attacks after
        // it are that mode's.
        e.switch_enemy_mode_before_attack(1);
        if e.flag(Flag::Silence) || e.content().get::<Spent>().is_some() {
            return;
        }
        e.content_mut().insert(Spent);
        e.remove("ab:barrel");
        let (x, y) = e.position();
        let s = &a.config::<(f64, Value)>().unwrap().1;
        let end = b.time() + num(s, "fixed_duration", 0.);
        let (aspd, dodge) = (num(s, "attack_speed", 0.), num(s, "prob", 0.));
        // The zone stays where it opened for its whole duration, whatever becomes of the barrel.
        let closed = Cell::new(false);
        b.hooks_mut().on_tick.when(None, 0, Watch::ANYONE | Watch::PLACES, move |b, _| {
            if closed.get() {
                return ON_CHANGE;
            }
            let open = b.time() < end - 1e-9;
            closed.set(!open);
            let all = 0..b.actors().len();
            b.lease_strongest(
                all,
                "ab:barrelZone",
                i,
                Grant::unranked(aspd), // the first zone's stay
                |b, j| {
                    let t = &b.actors()[j];
                    open && t.is_enemy() && t.is_alive() && !t.is_hidden() && t.body_near(x, y, 1.5)
                },
                |_, _| json!({"aspd":aspd,"dodgePhys":dodge}),
            );
            if open { end } else { ON_CHANGE }
        });
    }),
    ..Hooks::EMPTY
};
