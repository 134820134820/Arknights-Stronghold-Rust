// The hammer starts charged and charges
// again whenever blocking ends. Its
// next empowered melee attack adds 80%
// ATK before defence and consumes the
// mark on completion. Silence allows
// an ordinary attack while preserving
// the charge. At the base interval the
// empowered strike lands after 1.9
// seconds of a 2.767-second cast. Higher
// attack speed can shorten both times.
use super::*;

const POWER: &str = "enemy_chghmr_buff";
const CLIP: f64 = 83. / 30.; // Total duration of the heavy strike.
const EVENT: f64 = 1.9; // Time until the heavy strike lands.

#[derive(Debug, Default)]
struct Armed(bool);

/// The power hit under way: its cast start and when it strikes (cleared when interrupted).
#[derive(Debug)]
struct Swing(f64, f64);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    num(&input.skill("PowerHit")["bb"], "atk", 0.8)
}

fn strike(b: &mut Battle, i: usize, j: usize, cast: f64, atk: f64) {
    let live = b.actors()[i].content().get::<Swing>().is_some_and(|s| s.0 == cast);
    if !live {
        return;
    }
    b.actor_mut(i).content_mut().insert(Swing(f64::NAN, 0.));
    if !b.actors()[i].is_alive() || !b.actors()[j].is_alive() {
        return;
    }
    let actor = b.actor_mut(i);
    // The heavy strike's mark expires at cast end.
    actor.content_mut().get_or_default::<Armed>().0 = false;
    let mut buff = Buff::new(POWER, json!({"atkPct": atk}));
    buff.persist = true;
    actor.put(buff);
    let mut hit = DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack());
    hit.is_attack = true;
    hit.path = Some(AttackPath::Melee);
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
    // Stun, silence or death before impact
    // cancels the strike and preserves the mark.
    tick: Some(|b, i, _| {
        let now = b.time();
        let actor = b.actor_mut(i);
        if let Some(&Swing(cast, at)) = actor.content().get::<Swing>()
            && !cast.is_nan()
            && now < at + 1e-9
            && !can_cast_skill(actor, now, "PowerHit")
        {
            actor.content_mut().insert(Swing(f64::NAN, 0.));
        }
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
        let k = (actor.interval() / CLIP).clamp(0.1, 1.);
        let cast = b.time();
        let event = event_delay(b.frame(), EVENT, k);
        b.actor_mut(i).content_mut().insert(Swing(cast, cast + event));
        b.after_effect(event, false, move |b| strike(b, i, j, cast, atk));
        Some(CLIP * k)
    }),
    ..Hooks::EMPTY
};
