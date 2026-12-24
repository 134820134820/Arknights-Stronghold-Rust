use super::*;
use std::collections::BTreeSet;

#[derive(Debug)]
struct EliteCount {
    /// The seat's elite pieces, by index in the seat.
    elites: BTreeSet<usize>,
    /// Those on its board list, standing or fallen. A piece switched into the hand is not.
    listed: BTreeSet<usize>,
    key: String,
    attack: f64,
    hp: f64,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let attack = n(&ctx.p["atk_per_cnt"]);
    let hp = n(&ctx.p["max_hp_per_cnt"]);
    if attack > 0.0 || hp > 0.0 {
        let elites: BTreeSet<_> = (0..ctx.elite.len()).filter(|&i| ctx.elite[i]).collect();
        effects.add_seat_hook(EliteCount {
            listed: elites.clone(),
            elites,
            key: format!("band:{}", ctx.id),
            attack,
            hp,
        });
    }
    true
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        battle
            .hooks_mut()
            .on_battle_start
            .on(0, true, apply_opening);
        if battle.player_effect_rosters().any(|(effects, _)| !effects.seat_hooks::<EliteCount>().is_empty()) {
            battle.hooks_mut().on_deploy.on(-1000, false, register);
            battle.hooks_mut().on_bench_switch.on(0, false, |battle, left, _| {
                let (effects, local) = battle.owner_effects_mut(left).expect("a switched piece has a seat");
                for config in effects.seat_hooks_mut::<EliteCount>() {
                    config.listed.remove(&local);
                }
            });
        }
    });
}

fn apply_opening(battle: &mut Battle) {
    let mut grants = Vec::new();
    for (effects, roster) in battle.player_effect_rosters() {
        for config in effects.seat_hooks::<EliteCount>() {
            // Count living elites once after initial deployment and opening exits.
            let elites: Vec<_> = config
                .elites
                .iter()
                .map(|local| roster.start + local)
                .filter(|&i| battle.actors()[i].is_alive())
                .collect();
            let buff = config.buff(elites.len());
            grants.extend(elites.into_iter().map(|i| (i, buff.clone())));
        }
    }
    for (i, buff) in grants {
        battle.actor_mut(i).put(buff);
    }
}

/// An elite from the hand belongs to the seat from its landing on.
pub(super) fn land(battle: &mut Battle, unit: usize) {
    let (effects, local) = battle.owner_effects_mut(unit).expect("a landing character has a seat");
    for config in effects.seat_hooks_mut::<EliteCount>() {
        config.elites.insert(local);
    }
}

/// The elites on the board list, standing or fallen, are counted as a piece is registered. A hand piece is
/// registered before it trades places with the one it replaces, so an elite from the hand counts that piece and
/// not itself, each time it comes in.
fn register(battle: &mut Battle, unit: usize, _initial: bool) {
    if !battle.actors()[unit].is_operator() {
        return;
    }
    let present: BTreeSet<_> = battle.deployment_members(true).map(|(i, _)| i).collect();
    let Some((effects, local)) = battle.owner_effects_mut(unit) else {
        return;
    };
    let start = unit - local;
    let mut buffs = Vec::new();
    for config in effects.seat_hooks_mut::<EliteCount>() {
        if !config.elites.contains(&local) || config.listed.contains(&local) {
            continue;
        }
        config.listed.retain(|listed| present.contains(&(start + listed)));
        buffs.push((config.key.clone(), config.buff(config.listed.len()), config.listed.is_empty()));
        config.listed.insert(local);
    }
    for (key, buff, empty) in buffs {
        if empty {
            battle.actor_mut(unit).remove(&key);
        } else {
            battle.actor_mut(unit).put(buff);
        }
    }
}

impl EliteCount {
    fn buff(&self, count: usize) -> Buff {
        let count = count as f64;
        let mods = modifiers(self.attack * count, 0.0, self.hp * count);
        let mut buff = Buff::new(&self.key, Value::Object(mods));
        buff.persist = true;
        buff
    }
}
