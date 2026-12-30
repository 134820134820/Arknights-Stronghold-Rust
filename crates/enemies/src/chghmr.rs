// The hammer starts charged and charges
// again whenever blocking ends. Its
// next empowered melee attack adds 80%
// ATK before defence and consumes the
// mark on completion. Silence allows
// an ordinary attack while preserving
// the charge, and does not stop a heavy
// strike already begun. At the base
// interval the empowered strike lands
// after 1.9 seconds of a 2.767-second
// cast. Higher attack speed can shorten
// both times, a slowdown stretches them.
use super::*;

const POWER: &str = "enemy_chghmr_buff";
const CAST: Cast = Cast::AttackSpeed { clip: 83. / 30., max_scale: Some(1.) };
const EVENT: f64 = 1.9;

#[derive(Debug, Default)]
struct Armed(bool);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    num(&input.skill("PowerHit")["bb"], "atk", 0.8)
}

fn strike(b: &mut Battle, i: usize, j: usize, atk: f64, cast: AttackCast) {
    if !b.actors()[j].is_alive() {
        return;
    }
    let actor = b.actor_mut(i);
    // The heavy strike's mark expires at cast end.
    actor.content_mut().get_or_default::<Armed>().0 = false;
    let mut buff = Buff::new(POWER, json!({"atkPct": atk}));
    buff.persist = true;
    actor.put(buff);
    let mut hit = cast.damage(
        DamageType::Phys, b.actors()[i].attack(),
        DamagePath::Melee,
        AttackType::Normal,
    );
    hit.tags.push("chghmr:powerHit");
    b.deal_damage(j, hit);
    b.actor_mut(i).remove(POWER);
}

pub(super) const HOOKS: Hooks = Hooks {
    // Becoming blocked applies the mark even while silenced. The cast waits until silence ends.
    blocked: Some(|b, i, _, _| {
        b.actor_mut(i).content_mut().get_or_default::<Armed>().0 = true;
    }),
    tick_hidden: true,
    // An interrupt before impact (a stun, death) cancels the strike and preserves the mark.
    tick: Some(|b, i, _| {
        tick_skill(b.actor_mut(i), "PowerHit", 0.);
    }),
    attack_turn: Some(|b, i, ability, _| {
        let &atk = ability.config::<f64>()?;
        let actor = &b.actors()[i];
        let j = actor.blocker()?;
        if !actor.content().get::<Armed>().is_some_and(|a| a.0)
            || !can_cast_skill(actor, b.time(), "PowerHit")
        {
            return None;
        }
        let (seconds, event) = (CAST.seconds(actor), CAST.at(actor, EVENT));
        begin_skill(b.actor_mut(i), "PowerHit", 0., seconds);
        let cast = b.begin_enemy_attack(i, DamageType::Phys);
        on_skill_event(b, i, "PowerHit", event, move |b| strike(b, i, j, atk, cast));
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
