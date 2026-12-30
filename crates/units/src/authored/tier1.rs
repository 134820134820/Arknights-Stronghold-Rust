use simcore_engine::engine::{Battle, Flag, hooks::Watch};
use simcore_model::combat::Status;

#[derive(Debug, Default)]
struct AlchemyUnits(usize);

pub(super) fn throw_alchemy_unit(battle: &mut Battle) {
    battle.content_mut().get_or_default::<AlchemyUnits>().0 += 1;
}

pub(super) fn end_alchemy_unit(battle: &mut Battle) {
    battle.content_mut().get_or_default::<AlchemyUnits>().0 -= 1;
}

pub(super) fn alchemy_unit_out(battle: &Battle) -> bool {
    battle.content().get::<AlchemyUnits>().is_some_and(|units| units.0 > 0)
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
    battle.actor_mut(unit).set_sp_time_bonus(per_sec, condition);
}

pub(super) fn enemy_in_range(b: &Battle, i: usize) -> bool {
    b.range_has(i, false, 1)
}

/// Every hidden enemy in the source's current attack range is revealed from the frame it is there
/// to the frame it, or the source, is gone.
pub(super) fn reveal_aura(b: &mut Battle, i: usize) {
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        let up = b.actors()[i].alive && !b.actors()[i].hidden;
        let foes = b.spawned_indices();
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
