use super::*;

const HELD: &str = "boss:equipHeld";

/// What the piece gives, from its own talents.
#[derive(Clone, Copy, Debug)]
struct Gift {
    atk: f64,
    def: f64,
    value: f64,
    tremble: f64,
    window: f64,
}

/// A piece in an operator's hands.
#[derive(Debug)]
struct Held {
    gift: Gift,
    armed: bool,
    until: f64,
}

pub(super) fn can_hold(a: &Actor) -> bool {
    a.is_operator() && !a.buffs().iter().any(|buff| buff.key == HELD)
}

pub(super) fn offer(b: &mut Battle, piece: usize, talents: &Value) {
    let gift = Gift {
        atk: num(talents, "2.atk", 0.),
        def: num(talents, "2.def", 0.),
        value: num(talents, "2.value", 0.),
        tremble: num(talents, "2.not_combat", 0.),
        window: num(talents, "2.work_time", 0.),
    };
    b.actor_mut(piece).content_mut().insert(gift);
}

/// The wand's holder: the first damage it puts out after casting a skill, and all it puts out within `window` of that,
/// also does `value` Arts damage from no source and disarms the enemy in combat.
pub(super) fn watch_wands(b: &mut Battle, leader: usize) {
    b.hooks_mut().on_skill_start.on_owned(leader, 0, false, |b, holder, _| {
        let a = b.actor_mut(holder);
        if !can_hold(a)
            && let Some(held) = a.content_mut().get_mut::<Held>()
        {
            held.armed = true;
        }
    });
    b.hooks_mut().on_damage_output.on_owned(leader, 0, false, |b, target, event, _| {
        let Some(holder) = event.source else { return };
        if can_hold(&b.actors()[holder]) {
            return;
        }
        let (now, hostile) = (b.time(), b.actors()[target].is_enemy());
        let Some(held) = b.actor_mut(holder).content_mut().get_mut::<Held>() else {
            return;
        };
        if held.gift.value <= 0. {
            return;
        }
        let first = std::mem::take(&mut held.armed);
        if !hostile || !(first || now <= held.until + 1e-9) {
            return;
        }
        if first {
            held.until = held.until.max(now + held.gift.window);
        }
        let gift = held.gift;
        b.deal_damage(target, DamageEvent::classified(
            None, DamageType::Arts, gift.value,
            DamagePath::NotApplicable,
            AttackType::Normal,
        ));
        b.status(holder, target, Status::Tremble, gift.tremble);
    });
}

pub(super) fn read(_: AbilityInput<'_>) {}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let e = battle.actor_mut(i);
        let mut f = Buff::new("boss:equip", Value::Null);
        f.persist = true;
        f.flags = json!({"invulnerable":true,"untargetable":true,"noMove":true});
        e.put(f);
    }),
    tick: Some(|b, i, _| {
        let Some(&gift) = b.actors()[i].content().get::<Gift>() else {
            return;
        };
        let tile = b.actors()[i].tile();
        let Some(j) = b.ally_occupying_tile(tile).filter(|&j| can_hold(&b.actors()[j])) else {
            return;
        };
        let a = b.actor_mut(j);
        a.put(Buff::new(HELD, json!({"atkPct":gift.atk,"defPct":gift.def})));
        a.content_mut().insert(Held { gift, armed: false, until: f64::NEG_INFINITY });
        b.kill_wave_actor(i, None);
    }),
    ..Hooks::EMPTY
};
