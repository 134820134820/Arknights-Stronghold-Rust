use super::*;
use simcore_model::combat::Status;

#[derive(Debug)]
struct Shield {
    unit: usize,
    hp_ratio: f64,
}

pub(super) fn apply(i: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    effects.add_seat_hook(Shield {
        unit: i,
        hp_ratio: number(&p["hp_ratio"]).unwrap_or(1.0),
    });
}

/// Grants immunity to freeze, silence, stun,
/// levitation and sleep. Palsy still applies.
fn immune(status: Status) -> bool {
    matches!(
        status,
        Status::Freeze | Status::Silence | Status::Stun | Status::Levitate | Status::Sleep
    )
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks
        .on_before_status
        .on(0, false, |battle, _, target, event| {
            if !immune(event.status) {
                return;
            }
            let ratio = battle.actors()[target].hp_ratio();
            if let Some((effects, local)) = battle.owner_effects(target)
                && effects
                    .seat_hooks::<Shield>()
                    .iter()
                    .any(|shield| shield.unit == local && ratio > shield.hp_ratio)
            {
                event.cancel = true;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    // the acarm059 shield (不退者之盾, 浓缩嗅盐, 卫护系统) blocks silence and lets palsy through.
    #[test]
    fn shield_blocks_silence_and_lets_palsy_through() {
        for status in [
            Status::Freeze,
            Status::Silence,
            Status::Stun,
            Status::Levitate,
            Status::Sleep,
        ] {
            assert!(immune(status), "{status:?}");
        }
        for status in [
            Status::Palsy,
            Status::Fear,
            Status::Cold,
            Status::Attract,
            Status::Bind,
        ] {
            assert!(!immune(status), "{status:?}");
        }
    }
}
