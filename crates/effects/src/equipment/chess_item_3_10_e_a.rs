use super::*;
use simcore_model::combat::Status;

#[derive(Clone, Copy, Debug)]
struct Grenade {
    unit: usize,
    window: f64,
    stun: f64,
}

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    let Some(p) = p else { return };
    let window = n(&p["duration"]);
    let stun = n(&p["stun"]);
    if window > 0. && stun > 0. {
        effects.add_seat_hook(Grenade {
            unit: i,
            window,
            stun,
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_attack.on(0, false, |b, unit, targets, _, _| {
        let elapsed = b.time() - b.actors()[unit].deployed_at();
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        for item in effects.seat_hooks::<Grenade>().to_vec() {
            if item.unit == local && elapsed <= item.window + 1e-9 {
                for &target in targets {
                    if b.actors()[target].is_enemy() && b.actors()[target].alive {
                        b.status(unit, target, Status::Stun, item.stun);
                    }
                }
            }
        }
    });
}
