use super::*;
use simcore_engine::engine::{Battle, DeathReason};

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let buff = ctx.buff;
    let tag = ctx.tag;
    if let Some(unit) = ctx.unit() {
        let p = &buff["p"];
        let start_dead = enabled(&p["start_dead"]);
        let left = p["max_respawn_cnt"]
            .as_i64()
            .ok_or_else(|| unsupported("command revive count", tag))?;
        if left > 0 {
            effects.add_hook(ReviveOnExit::guaranteed(12, Some(unit), left));
        }
        if start_dead {
            effects.add_hook(OpeningExit(unit));
        }
    }
    Ok(())
}

fn rebuild(b: &mut Battle, unit: usize) {
    if b.actors()[unit].is_alive() {
        b.retreat(unit, DeathReason::Raid, false, false);
        b.redeploy_operator(unit, None, None);
    }
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        battle.hooks_mut().on_battle_start.on(0, true, |b| b.at_auto_chess_mode_change(|b| {
            let exits: Vec<_> = b.player_effect_rosters()
                .flat_map(|(effects, roster)| {
                    effects.hooks::<OpeningExit>().iter().map(move |exit| roster.start + exit.0)
                })
                .collect();
            for unit in exits {
                rebuild(b, unit);
            }
        }));
    });
}
