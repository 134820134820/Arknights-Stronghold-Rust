//! 黄金回响, the device the lion leaves where it wakes a wand. It is on the enemy's side, and operators attack it like any
//! enemy. It shoots Arts at the most hated operator in the diamond around it. Its numbers are the same at every level, and
//! no round effect reaches it.
use super::*;
use simcore_model::{grid::Tile, projectile_flight::flight};

pub const KEY: &str = "trap_185_vtlntw";
const REACH: i32 = 2;

pub(super) fn read(_: AbilityInput<'_>) {}

pub fn record() -> Value {
    // The clip is 1.633333 s with the shot at 0.6, and stretches over the whole interval.
    json!({
        "key": KEY, "name": "黄金回响", "maxHp": 8000., "atk": 425., "def": 150., "res": 70., "aspd": 100., "bat": 3.8,
        "rangeRadius": REACH, "applyWay": "RANGED", "dmgType": "arts", "motion": "WALK", "massLevel": 0.,
        "moveSpeed": 0., "tauntLevel": -1., "lpr": 0., "notCountInTotal": true, "hooks": ["goldenEcho"],
        "attackTiming": {"T": 49. / 30., "s": 1., "event": 0.6, "wait": 1, "mas": -1., "preDelay": 0., "interrupt": 0,
            "model": 2},
        "ability": {"key": "goldenEcho", "kind": "goldenEcho"},
    })
}

pub(super) fn place(b: &mut Battle, tile: Tile) {
    b.spawn_enemy_device(record(), tile);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, _| {
        let mut fixed = Buff::new("echo:fixed", Value::Null);
        fixed.flags = json!({"noMove": true, "unblockable": true, "noDisplace": true});
        fixed.persist = true;
        b.actor_mut(i).put(fixed);
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        projectile_speed: Some(flight("projectile_trap_vtlntw").speed),
        ..Default::default()
    }),
    // The radius takes in the bodies at a knight's move, which the diamond's tiles leave out.
    lock_targets: Some(|b, i, _, targets| {
        let (row, col) = b.actors()[i].tile();
        *targets = b.enemy_skill_targets(i, f64::from(REACH));
        targets.retain(|&j| {
            let (r, c) = b.actors()[j].tile();
            (r - row).abs() + (c - col).abs() <= REACH
        });
        targets.truncate(1);
    }),
    ..Hooks::EMPTY
};
