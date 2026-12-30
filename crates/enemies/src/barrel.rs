// The barrel's attack and aura.
use super::*;
use std::cell::Cell;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, Value) {
    (
        a.talent_or("1.move_speed", 1.),
        a.skill("BlockedBoom")["bb"].clone(),
    )
}
const BOOM: &str = "BlockedBoom";
const CAST: Cast = Cast::Clip(44. / 30.);
const EVENT: f64 = 0.7;
const ZONE_SECONDS: f64 = 10.;
const ZONE_RADIUS: f64 = 2.;

#[derive(Debug)]
struct Spent;

fn boom(b: &mut Battle, i: usize, s: &Value) {
    let a = &b.actors()[i];
    let (row, col) = a.tile();
    if let Some(j) = a.blocker() {
        let amount = a.attack() * num(s, "blockee_atk_scale", 1.);
        b.deal_damage(j, DamageEvent::classified(
            Some(i), DamageType::Phys, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        ));
    }
    let (x, y) = (f64::from(col), f64::from(row));
    let end = b.time() + ZONE_SECONDS;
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
            Grant::unranked(aspd),
            |b, j| {
                let t = &b.actors()[j];
                open && t.is_enemy()
                    && t.is_alive()
                    && !t.is_hidden()
                    && !t.is_flying()
                    && t.overlaps_circle(x, y, ZONE_RADIUS)
            },
            |_, _| json!({"aspd":aspd,"dodgePhys":dodge}),
        );
        if open { end } else { ON_CHANGE }
    });
}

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
    // The barrel moves at triple speed until its first block.
    blocked: Some(|b, i, _, _| {
        let e = b.actor_mut(i);
        e.remove("ab:barrel");
        switch_mode(e, 1);
    }),
    tick_hidden: true,
    tick: Some(|b, i, _| {
        tick_skill(b.actor_mut(i), BOOM, 0.);
    }),
    // The explosion goes before M2's own attack, once; silence only puts it off.
    attack_turn: Some(|b, i, ability, own_only| {
        let e = &b.actors()[i];
        if own_only
            || e.enemy_mode() != 1
            || e.content().get::<Spent>().is_some()
            || !can_cast_skill(e, b.time(), BOOM)
        {
            return None;
        }
        let s = ability.config::<(f64, Value)>()?.1.clone();
        let (seconds, event) = (CAST.seconds(e), CAST.at(e, EVENT));
        let e = b.actor_mut(i);
        e.content_mut().insert(Spent);
        begin_skill(e, BOOM, 0., seconds);
        on_skill_event(b, i, BOOM, event, move |b| boom(b, i, &s));
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
