// Shared helpers: conditional SP recovery, enemy-in-range checks and reveal.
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
    b.range_has(i, false, 1)
}

/// Reveal suppresses invisibility while the enemy is
/// inside the aura. Refresh the short duration each
/// frame so exposure ends as soon as coverage lapses.
pub(super) const AURA_REVEAL: f64 = 2. * DT + 0.05;

/// Check reveal after movement and
/// buff updates on every frame. An
/// enemy entering the aura is visible
/// that frame. Leaving the area or losing
/// the source immediately removes this
/// source's reveal from the enemy.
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
