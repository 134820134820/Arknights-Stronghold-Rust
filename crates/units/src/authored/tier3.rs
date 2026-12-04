// server/sim/content/kits/shared/tier3.js — helpers of the tier-3 kits.
use serde_json::Value;
use simcore_engine::engine::{Battle, Buff};
use std::collections::BTreeMap;

/// Units each tile aura of a holder buffed on its last update (`cur` of tier3.js aura).
#[derive(Debug, Default)]
pub(super) struct Auras(BTreeMap<&'static str, Vec<usize>>);

fn drop_from(battle: &mut Battle, i: usize, j: usize, key: &str) {
    let a = battle.actor_mut(j);
    if a.buffs.iter().any(|b| b.key == key && b.source == Some(i)) {
        a.remove(key);
    }
}

/// tier3.js aura: one update. Every alive, deployed, visible non-device enemy whose body stands on the holder's
/// current range and for which `mods` gives a value gets `key` for max(2·interval, 0.1) + 0.05 s (refresh
/// 'extend': the longer time, the new mods, the first source kept); units that left lose the holder's buff.
pub(super) fn aura(
    battle: &mut Battle,
    i: usize,
    key: &'static str,
    interval: f64,
    mods: &dyn Fn(&Battle, usize) -> Option<Value>,
) {
    let keys = battle.actors()[i].range_keys().to_vec();
    aura_matching(battle, i, key, interval, |battle, j| {
        let x = &battle.actors()[j];
        if x.is_enemy() && !x.hidden && !x.device && battle.body_in_keys(j, &keys) {
            mods(battle, j)
        } else {
            None
        }
    });
}

pub(super) fn aura_matching(
    battle: &mut Battle,
    i: usize,
    key: &'static str,
    interval: f64,
    mods: impl Fn(&Battle, usize) -> Option<Value>,
) {
    let dur = (interval * 2.0).max(0.1) + 0.05;
    let mut next = vec![];
    if battle.actors()[i].alive {
        for j in 0..battle.actors().len() {
            if !battle.actors()[j].alive {
                continue;
            }
            let Some(m) = mods(battle, j) else { continue };
            let x = battle.actor_mut(j);
            let old = x.buffs.iter().find(|b| b.key == key);
            let mut b = Buff::new(key, m);
            b.left = old.map_or(dur, |o| o.left.max(dur));
            b.source = old.map_or(Some(i), |o| o.source);
            b.seq = old.map_or(b.seq, |o| o.seq);
            x.put(b);
            next.push(j);
        }
    }
    let cur = std::mem::replace(
        battle
            .actor_mut(i)
            .content_mut()
            .get_or_default::<Auras>()
            .0
            .entry(key)
            .or_default(),
        next.clone(),
    );
    for j in cur {
        if !next.contains(&j) {
            drop_from(battle, i, j, key);
        }
    }
}

/// update.clear(): drop everything this aura applied.
pub(super) fn aura_clear(battle: &mut Battle, i: usize, key: &'static str) {
    let cur = battle
        .actor_mut(i)
        .content_mut()
        .get_or_default::<Auras>()
        .0
        .remove(key)
        .unwrap_or_default();
    for j in cur {
        drop_from(battle, i, j, key);
    }
}

// kits/shared/tier3.js installFunnelPrune: a dropped target loses its ramp before launch.
pub(super) fn install_funnel_prune(hooks: &mut simcore_engine::engine::hooks::Hooks, owner: usize) {
    hooks
        .on_before_attack
        .on_owned(owner, -100, false, |b, i, targets, _, _| {
            if b.hook_owner() == Some(i)
                && b.actors()[i]
                    .funnel_target()
                    .is_some_and(|(target, _)| !targets.contains(&target))
            {
                b.actor_mut(i).set_funnel_target(None);
            }
        });
}
