use super::*;
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::{combat::Status, grid::Tile};

#[derive(Debug)]
struct FearMark {
    tile: Tile,
    player: String,
    duration: f64,
    /// Enemies (actor index) this mark has already feared. act3autochess_band19_buff keeps `triggered`
    /// on each enemy's own buff blackboard, so every enemy is feared once when it first enters the tile.
    feared: Vec<usize>,
}

impl FearMark {
    /// The enemies on the tile this tick that the mark has not feared yet, recorded as feared.
    fn newcomers(&mut self, on_tile: impl IntoIterator<Item = usize>) -> Vec<usize> {
        let fresh: Vec<_> = on_tile.into_iter().filter(|i| !self.feared.contains(i)).collect();
        self.feared.extend(&fresh);
        fresh
    }
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    effects.add_seat_hook(FearMark {
        tile: ctx.tile()?,
        player: s(&ctx.player["playerId"]).to_owned(),
        duration: n(&ctx.buff["p"]["fear"]),
        feared: Vec::new(),
    });
    Ok(())
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        battle.hooks_mut().on_tick.on(0, false, |battle, _| tick(battle));
    });
}

fn tick(battle: &mut Battle) {
    for seat in 0..battle.player_effect_rosters().count() {
        for index in 0..battle.field_effects(seat).seat_hooks::<FearMark>().len() {
            let mark = &battle.field_effects(seat).seat_hooks::<FearMark>()[index];
            let duration = mark.duration;
            let Some(tile) = battle.map_player_tile(&mark.player, mark.tile) else {
                continue;
            };
            let on_tile: Vec<_> = battle
                .actors()
                .iter()
                .enumerate()
                // act3autochess_band19_buff fires on ON_OWNER_ROOT_TILE_CHANGED and checks the enemy's position
                // (AutoChessCheckPosition): its root tile, the tile its position stands in, not every tile its body
                // covers. Upstream f2d9d038. [ASSUMED] AutoChessCheckPosition compares that root tile with the mark
                // (not read); an enemy born on the tile without changing tiles is a gap the per-tick check fills.
                .filter(|(_, actor)| actor.alive && actor.is_enemy() && actor.tile() == tile)
                .map(|(i, _)| i)
                .collect();
            // Entering the marked tile uses up that enemy's trigger even when fear is refused.
            let fresh = battle.field_effects_mut(seat).seat_hooks_mut::<FearMark>()[index].newcomers(on_tile);
            for target in fresh {
                battle.apply_status(None, target, StatusEvent::new(Status::Fear, duration));
            }
        }
    }
}
