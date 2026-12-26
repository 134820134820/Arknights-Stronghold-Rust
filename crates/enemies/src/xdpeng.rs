// Once a displacement ends, the enemy tries to cast its mode switch, at once and then every 0.1 s
// until it succeeds. The cast interrupts the current action, clears palsy and lasts 1.666667 s, longer
// when slowed. When it ends, interrupted or not, the enemy drops its egg and enters its speed mode.
use super::*;
use super::channel::casting;

/// Length of the mode-switch cast.
const SWITCH_CLIP: f64 = 50. / 30.;
/// Seconds between two checks for a mode switch.
const RETRY: f64 = 0.1;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("speed.move_speed", 0.)
}

#[derive(Clone, Copy, Debug)]
enum Switch {
    /// Unbalanced: the trigger comes as that ends.
    Unbalanced,
    /// The skill is tried at this time.
    Trying(f64),
    /// The switch cast `serial` is under way.
    Casting(u64),
    /// In speed mode.
    Done,
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|a, _| EnemyAttackProfile {
        no_air_targets: true,
        suppress: matches!(a.content().get::<Switch>(), Some(Switch::Done)),
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let now = b.time();
        let a = b.actor_mut(i);
        tick_skill(a, "switch", 0.);
        let unbalanced = a.displacement_active(now);
        let next = match a.content().get::<Switch>().copied() {
            None if unbalanced => Switch::Unbalanced,
            None | Some(Switch::Done) => return,
            Some(Switch::Unbalanced) if unbalanced => return,
            Some(Switch::Unbalanced) => Switch::Trying(now),
            Some(phase) => phase,
        };
        let next = match next {
            Switch::Trying(at) if now >= at - 1e-9 => {
                // Silence does not stop the switch. It ends an active palsy but keeps accumulated palsy stacks.
                if a.can_cast_enemy_skill(now, false) {
                    a.clear_palsying(now);
                    // The action under way ends first.
                    interrupt_casts(a);
                    let cast = Cast::Clip(SWITCH_CLIP).seconds(a);
                    begin_skill(a, "switch", 0., cast);
                    Switch::Casting(cast_serial(a, "switch"))
                } else {
                    Switch::Trying(at + RETRY)
                }
            }
            Switch::Casting(serial) if !casting(a, "switch", serial) => {
                let mut buff = Buff::new(
                    "ab:noEgg",
                    // The speed boost doubles movement speed.
                    json!({"moveMul": helpers::final_scaler(*ability.config::<f64>().unwrap())}),
                );
                buff.persist = true;
                buff.flags = json!({"unblockable":true});
                a.put(buff);
                Switch::Done
            }
            phase => phase,
        };
        a.content_mut().insert(next);
    }),
    ..Hooks::EMPTY
};
