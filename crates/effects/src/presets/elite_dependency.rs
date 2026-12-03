use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct OpeningElite {
    members: Vec<bool>,
    key: String,
    attack: f64,
    hp: f64,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let attack = n(&ctx.p["atk_per_cnt"]);
    let hp = n(&ctx.p["max_hp_per_cnt"]);
    if (attack > 0.0 || hp > 0.0) && ctx.elite.contains(&true) {
        effects
            .seat_state
            .get_or_default::<Vec<OpeningElite>>()
            .push(OpeningElite {
                members: ctx.elite.to_vec(),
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
    });
}

fn apply_opening(battle: &mut Battle) {
    let initial: &Battle = battle;
    let grants: Vec<_> = initial
        .player_effect_rosters()
        .flat_map(|(effects, roster)| {
            effects
                .seat_state
                .get::<Vec<OpeningElite>>()
                .into_iter()
                .flatten()
                .map(move |config| config.grant(initial, roster.clone()))
        })
        .collect();
    for (elites, key, mods) in grants {
        for i in elites {
            let mut buff = Buff::new(&key, mods.clone());
            buff.persist = true;
            battle.actor_mut(i).put(buff);
        }
    }
}

impl OpeningElite {
    fn grant(
        &self,
        battle: &Battle,
        roster: std::ops::Range<usize>,
    ) -> (Vec<usize>, String, Value) {
        // Count living elites once after initial deployment and opening exits.
        let elites: Vec<_> = roster
            .zip(&self.members)
            .filter(|&(i, elite)| *elite && battle.actors()[i].is_alive())
            .map(|(i, _)| i)
            .collect();
        let count = elites.len() as f64;
        let mods = Value::Object(modifiers(self.attack * count, 0.0, self.hp * count));
        (elites, self.key.clone(), mods)
    }
}
