use super::*;
use simcore_model::grid::Tile;
use std::collections::BTreeSet;

const KEY: &str = "enemy_2048_smgrd";

#[derive(Clone, Debug)]
pub(super) struct Domain {
    aspd: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Domain {
    Domain {
        aspd: input.talent_or("BlackFog.attack_speed", 0.),
        scale: input.talent_or("DamageUp.atk_scale", 1.),
    }
}

/// Moving adds the nine tiles around the owner to the permanent fog shared by these enemies.
#[derive(Debug)]
struct Fog(BTreeSet<Tile>);

/// Installed by the battle's first such enemy, `source`.
fn install(battle: &mut Battle, source: usize, aspd: f64) {
    if battle.content().get::<Fog>().is_some() {
        return;
    }
    battle.content_mut().insert(Fog(BTreeSet::new()));
    battle.hooks_mut().on_tick.when(None, 0, Watch::ANYONE, move |b, _| {
        let owners: Vec<Tile> = b
            .actors()
            .iter()
            .filter(|a| a.key() == KEY && a.is_alive() && !a.is_hidden())
            .map(Actor::tile)
            .collect();
        let fog = b.content_mut().get_mut::<Fog>().unwrap();
        for (r, c) in owners {
            fog.0.extend((-1..=1).flat_map(|dr| (-1..=1).map(move |dc| (r + dr, c + dc))));
        }
        b.lease_strongest(
            0..b.actors().len(),
            "ab:blackFog",
            source,
            aspd,
            |b, j| {
                let ally = &b.actors()[j];
                !ally.is_enemy() && !ally.is_device() && ally.is_alive() && !ally.is_hidden() && fogged(b, j)
            },
            |_, _| json!({"aspd": aspd}),
        );
        ON_CHANGE
    });
}

fn fogged(battle: &Battle, j: usize) -> bool {
    battle.content().get::<Fog>().is_some_and(|fog| fog.0.contains(&battle.actors()[j].tile()))
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let aspd = ability.config::<Domain>().unwrap().aspd;
        install(battle, i, aspd);
    }),
    hit_out: Some(|battle, _, j, ability, damage| {
        if damage.is_attack() && !battle.actors()[j].is_enemy() && fogged(battle, j) {
            damage.amount *= ability.config::<Domain>().unwrap().scale;
        }
    }),
    ..Hooks::EMPTY
};
