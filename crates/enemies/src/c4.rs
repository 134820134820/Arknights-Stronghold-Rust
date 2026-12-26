// The C4 skill: the bomb is created 0.6 s into a 4.8 s cast, sticks to its target and goes off 3.2 s later,
// hitting only the bombed unit.
// At half HP or less the enemy changes mode. That mode's C4 takes up to three targets and starts ready; the
// default mode's takes one target and starts on initCooldown. Each mode's C4 has its own timer, which stands
// still while the enemy is in the other mode.
use super::helpers::hurt;
use super::*;

/// Seconds from the start of the cast to the bomb's creation.
const BOMB_CREATED: f64 = 0.6;
/// Seconds the bomb stays attached before it goes off.
const BOMB_FUSE: f64 = 3.2;
/// The Skill clip's length; the cast holds the attack turn this long.
const CAST: f64 = 4.8;
/// Target cap of the half-health mode's C4; the default mode's takes one.
const T1_TARGETS: usize = 3;

/// Whether the actor is in mode T1 (half health or less), as last seen by the tick.
#[derive(Debug, Default)]
struct HalfHealthMode(bool);

/// The timer of the C4 under the mode the enemy is not in, standing still; the "C4" slot holds the current one's.
#[derive(Debug)]
struct OtherC4(f64);

pub(super) fn read(a: AbilityInput<'_>) -> Value {
    a.skill("C4").clone()
}

fn in_t1(e: &Actor) -> bool {
    e.effective_hp_ratio() <= 0.5 + 1e-9
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = a.config::<Value>().unwrap();
        let initial = num(s, "initCooldown", 0.);
        let e = b.actor_mut(i);
        let t1 = e.is_alive() && in_t1(e);
        let was = std::mem::replace(&mut e.content_mut().get_or_default::<HalfHealthMode>().0, t1);
        if was != t1 {
            switch_mode(e, usize::from(t1));
            let leaving = skill_timer(e, "C4").unwrap_or(initial);
            // T1's C4 was never attached before the first switch: it is still at its init cooldown, 0.
            let arriving = e.content().get::<OtherC4>().map_or(0., |c| c.0);
            set_skill_timer(e, "C4", arriving);
            e.content_mut().insert(OtherC4(leaving));
        }
        tick_skill(e, "C4", initial);
    }),
    attack_turn: Some(|b, i, a, own_only| {
        let s = a.config::<Value>().unwrap();
        let e = &b.actors()[i];
        // Both C4s go only for the attack's own target.
        if own_only
            || s.is_null()
            || !can_cast_skill(e, b.time(), "C4")
            || skill_timer(e, "C4").unwrap_or(num(s, "initCooldown", 0.))
                > 1e-9
        {
            return None;
        }
        let ts = b.enemy_skill_targets(
            i,
            num(&s["bb"], "range_radius", e.enemy_definition()?.range_radius),
        );
        if ts.is_empty() {
            return None;
        }
        let n = if in_t1(e) { T1_TARGETS } else { 1 };
        let scale = num(&s["bb"], "atk_scale", 1.);
        let targets: Vec<_> = ts
            .into_iter()
            .take(n)
            .map(|j| (j, b.actors()[j].deployment()))
            .collect();
        let e = b.actor_mut(i);
        begin_skill(e, "C4", num(s, "cooldown", 0.), Cast::Clip(CAST).seconds(e));
        on_skill_event(b, i, "C4", BOMB_CREATED, move |b| {
            let amount = b.actors()[i].attack() * scale;
            for (target, deployment) in targets.iter().copied() {
                let t = &b.actors()[target];
                if !t.is_alive() || t.deployment() != deployment {
                    continue;
                }
                // A cast that ends early clears its bombs.
                on_skill_event(b, i, "C4", BOMB_FUSE, move |b| {
                    let t = &b.actors()[target];
                    if t.is_alive() && t.deployment() == deployment {
                        hurt(b, Some(i), target, amount, DamageType::Phys);
                    }
                });
            }
        });
        Some(CAST)
    }),
    ..Hooks::EMPTY
};
