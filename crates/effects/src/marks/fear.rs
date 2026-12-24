use super::*;
use simcore_engine::engine::hooks::Watch;
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::{combat::Status, grid::Tile};

#[derive(Debug)]
struct FearMark {
    tile: Tile,
    player: String,
    duration: f64,
    /// Record enemies already feared by this mark.
    /// Only the first entry onto its tile triggers fear for each enemy.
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
        if battle.player_effect_rosters().any(|(e, _)| !e.seat_hooks::<FearMark>().is_empty()) {
            battle.hooks_mut().on_tick.watch(None, Watch::ANYONE, |battle, _| tick(battle));
        }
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
                // Test the tile containing the enemy's position against
                // the mark. The simulation checks every tick so an
                // enemy spawned directly on the mark can trigger it.
                // Tiles covered only by the edge of the enemy do not count.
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
