// server/sim/content/kits/shared/tier1.js: spTimeBonus, enemyInRange, installReveal.
use simcore_engine::engine::{Battle, DT, Flag, SpSource};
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
            if b.hook_owner() == Some(i)
                && reason == SpSource::Time
                && let Some(bonus) = b.actors()[i].content().get::<SpTimeBonus>()
                && (bonus.condition)(b, i)
            {
                *amount += bonus.per_sec * DT;
            }
        });
}

pub(super) fn enemy_in_range(b: &Battle, i: usize) -> bool {
    !b.current_range_targets(i, true, false, None, 1).is_empty()
}

pub(super) const AURA_REVEAL: f64 = 2. * DT + 0.05;

/// Install a reveal aura on unit `i`: every tick in the tick hook — after movement and the buff clock, as JS
/// revealEveryTick (battle.on('tick')) — while the unit is on the field. An effect timer ran at the start of the tick,
/// so an enemy entering the range was revealed one tick late (jsbase: tier2-29140015-14 @828 and three more).
/// It is held only while the enemy is in range and the source is on the field: an enemy that left the range, or every
/// one when the source fell or left, loses this source's reveal at once (svrash / udflow / jesca2 / rmixer aura
/// prefabs: the buff goes when the target leaves the range and when the ability is detached; review astra-7 [11]).
pub(super) fn reveal_aura(b: &mut Battle, i: usize) {
    b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
        let Some(i) = b.hook_owner() else { return };
        let a = &b.actors()[i];
        let now = if a.alive && !a.hidden {
            reveal_in_range(b, i)
        } else {
            Vec::new()
        };
        let held = std::mem::replace(
            &mut b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<RevealHeld>()
                .0,
            now.clone(),
        );
        for j in held.into_iter().filter(|j| !now.contains(j)) {
            let key = Status::Reveal.key();
            let foe = b.actor_mut(j);
            if foe
                .buffs()
                .iter()
                .any(|f| f.key == key && f.source == Some(i))
            {
                foe.remove(key);
            }
        }
    });
}

/// The enemies a reveal aura holds its reveal on (reveal_aura).
#[derive(Debug, Default)]
struct RevealHeld(Vec<usize>);

/// A reveal aura over the source's current attack range, run every tick (see AURA_REVEAL): the enemies it holds.
pub(super) fn reveal_in_range(b: &mut Battle, i: usize) -> Vec<usize> {
    let mut held = Vec::new();
    for j in b.operator_count()..b.actors().len() {
        let foe = &b.actors()[j];
        if foe.is_enemy()
            && foe.alive
            && !foe.hidden
            && foe.flag(Flag::Stealth)
            && b.body_in_current_range(i, j)
        {
            b.status(i, j, Status::Reveal, AURA_REVEAL);
            held.push(j);
        }
    }
    held
}
