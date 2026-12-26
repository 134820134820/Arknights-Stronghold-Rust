// Shared helpers: conditional SP recovery, enemy-in-range checks and reveal.
use simcore_engine::engine::{Battle, Flag, SpSource, hooks::Watch};
use simcore_model::combat::Status;

#[derive(Debug)]
struct SpTimeBonus {
    per_sec: f64,
    condition: fn(&Battle, usize) -> bool,
}

pub(super) fn sp_time_bonus(
    battle: &mut Battle,
    unit: usize,
    per_sec: f64,
    condition: fn(&Battle, usize) -> bool,
) {
    if !(per_sec > 0.) {
        return;
    }
    battle
        .actor_mut(unit)
        .content_mut()
        .insert(SpTimeBonus { per_sec, condition });
    battle
        .hooks_mut()
        .on_sp_gain
        .on_owned(unit, 0, false, |b, i, amount, reason, _| {
            let dt = b.dt();
            if b.hook_owner() == Some(i)
                && reason == SpSource::Time
                && let Some(bonus) = b.actors()[i].content().get::<SpTimeBonus>()
                && (bonus.condition)(b, i)
            {
                *amount += bonus.per_sec * dt;
            }
        });
}

pub(super) fn enemy_in_range(b: &Battle, i: usize) -> bool {
    b.range_has(i, false, 1)
}

/// Every hidden enemy in the source's current attack range is revealed from the frame it is there
/// to the frame it, or the source, is gone.
pub(super) fn reveal_aura(b: &mut Battle, i: usize) {
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        let up = b.actors()[i].alive && !b.actors()[i].hidden;
        let foes = b.operator_count()..b.actors().len();
        b.lease_timed_status(i, foes, Status::Reveal, |b, j| {
            let foe = &b.actors()[j];
            up && foe.is_enemy()
                && foe.alive
                && !foe.hidden
                && foe.flag(Flag::Stealth)
                && b.body_in_current_range(i, j)
        });
    });
}

