use super::*;
use simcore_engine::engine::{Actor, SkillCostRounding};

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
    if ctx.tier >= 2 {
        let ratio = number(&ctx.p["sp_ratio"]).unwrap_or(1.);
        for (owner, _) in ctx.elite.iter().enumerate().filter(|(_, elite)| **elite) {
            effects.add_seat_hook(SuntCost { owner, ratio });
        }
    }
    Ok(())
}

fn apply_cost(actor: &mut Actor, ratio: f64) {
    if actor.skill_definition().is_none() || actor.content().get::<SuntApplied>().is_some() {
        return;
    }
    actor.content_mut().insert(SuntApplied);
    actor.set_sp_cost_multiplier(
        actor.sp_cost_multiplier() * ratio,
        Some(SkillCostRounding::Ceil),
    );
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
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
        for (unit, ratio) in costs {
            apply_cost(battle.actor_mut(unit), ratio);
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
        apply_cost(battle.actor_mut(unit), config.ratio);
    });
}
