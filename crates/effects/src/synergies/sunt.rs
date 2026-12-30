use super::*;
use simcore_engine::engine::Actor;

#[derive(Clone, Copy, Debug)]
struct SuntCost {
    owner: usize,
    ratio: f64,
}

#[derive(Debug, Default)]
struct SuntApplied;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    ctx.buff(
        effects,
        modifiers(n(&ctx.p["power_atk"]), 0., 0.),
        |i, _| ctx.elite[i],
    );
    if ctx.elite.iter().filter(|&&elite| elite).count() as f64 >= n(&ctx.p["ex_char_cnt"]) {
        let ratio = number(&ctx.p["sp_ratio"]).unwrap_or(1.);
        for (owner, _) in ctx.elite.iter().enumerate().filter(|(_, elite)| **elite) {
            effects.add_seat_hook(SuntCost { owner, ratio });
        }
    }
    Ok(())
}

// Applied once per actor; the changed cost survives redeployment.
fn apply_cost(actor: &mut Actor, ratio: f64) {
    let Some(cost) = actor.current_sp_cost() else {
        return;
    };
    if actor.content().get::<SuntApplied>().is_some() {
        return;
    }
    actor.content_mut().insert(SuntApplied);
    // The product is taken in single precision, which can change the rounded-up cost.
    actor.set_sp_cost((cost as f32 * ratio as f32).ceil() as f64);
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    // The SP costs change once, at battle start.
    hooks.on_roster_setup.on(1, true, |battle| {
        let costs: Vec<_> = battle
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects
                    .seat_state
                    .get::<Vec<SuntCost>>()
                    .into_iter()
                    .flatten()
                    .map(move |config| (roster.start + config.owner, config.ratio))
            })
            .collect();
        if !costs.is_empty() {
            battle.at_auto_chess_mode_change(move |battle| {
                for (unit, ratio) in costs {
                    apply_cost(battle.actor_mut(unit), ratio);
                }
            });
        }
    });
    hooks.on_deploy.on(0, false, |battle, unit, _| {
        let Some(owner) = battle.actors()[unit]
            .summon_owner()
            .filter(|&owner| owner != unit)
        else {
            return;
        };
        let Some((effects, index)) = battle.owner_effects(owner) else {
            return;
        };
        let Some(config) = effects
            .seat_state
            .get::<Vec<SuntCost>>()
            .and_then(|costs| costs.iter().find(|config| config.owner == index))
            .copied()
        else {
            return;
        };
        battle.at_auto_chess_mode_change(move |battle| {
            apply_cost(battle.actor_mut(unit), config.ratio);
        });
    });
}
