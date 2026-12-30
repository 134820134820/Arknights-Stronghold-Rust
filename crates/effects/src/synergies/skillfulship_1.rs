use super::*;
use simcore_engine::engine::{Attr, Battle, hooks::Watch};

const BOND: &str = "skillfulShip";
const AURA: &str = "bond:skillfulShip";

#[derive(Debug)]
struct Skillful {
    members: Vec<usize>,
    /// The units that hold the buff, and whether the four-side range already covers them.
    covered: Vec<(usize, bool)>,
    applied_layers: f64,
    base: f64,
    per_layer: f64,
    /// From this many layers on the bond covers all eight tiles around a member.
    wide: f64,
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Skillful>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(i, _)| i)
        .collect();
    if !members.is_empty() {
        effects.seat_state.insert(Skillful {
            members,
            covered: Vec::new(),
            applied_layers: effects.layers.live(BOND),
            base: n(&ctx.p["base_attack_speed"]),
            per_layer: n(&ctx.p["attack_speed_per_stack"]),
            wide: number(&ctx.p["power_bond_stack_cnt"]).unwrap_or(f64::INFINITY),
        });
    }
    Ok(())
}

pub(super) fn apply_layers(b: &mut Battle, seat: usize) {
    let effects = b.field_effects_mut(seat);
    let layers = effects.layers.live(BOND);
    if let Some(skillful) = effects.seat_state.get_mut::<Skillful>() {
        skillful.applied_layers = layers;
        refresh(b, seat);
    }
}

fn refresh(b: &mut Battle, seat: usize) {
    let Some(skillful) = b.field_effects_mut(seat).seat_state.get_mut::<Skillful>() else {
        return;
    };
    let layers = skillful.applied_layers;
    let aspd = skillful.base + skillful.per_layer * layers;
    let wide = layers >= skillful.wide;
    let covered = std::mem::take(&mut skillful.covered);
    for &(i, beside) in &covered {
        if b.actors()[i].alive {
            b.hold_stats(i, AURA, (beside || wide).then_some([(Attr::Aspd, aspd)]));
        }
    }
    if let Some(skillful) = b.field_effects_mut(seat).seat_state.get_mut::<Skillful>() {
        skillful.covered = covered;
    }
}

fn land(b: &mut Battle, i: usize) {
    let actor = &b.actors()[i];
    if !masked_in(actor) {
        return;
    }
    let (Some(seat), (row, col)) = (actor.field_seat(), actor.tile()) else {
        return;
    };
    let (effects, roster) = b.player_effect_roster(seat);
    let Some(skillful) = effects.seat_state.get::<Skillful>() else {
        return;
    };
    let steps = skillful.members.iter().filter_map(|&local| {
        let member = &b.actors()[roster.start + local];
        let (r, c) = member.rest_tile();
        let (dr, dc) = ((r - row).abs(), (c - col).abs());
        ((member.alive || member.is_waiting_operator()) && dr <= 1 && dc <= 1).then_some(dr + dc)
    });
    let nearest = steps.min();
    let skillful = b.field_effects_mut(seat).seat_state.get_mut::<Skillful>().unwrap();
    skillful.covered.retain(|&(unit, _)| unit != i);
    if let Some(steps) = nearest {
        skillful.covered.push((i, steps < 2));
    } else {
        b.hold_stats::<1>(i, AURA, None);
    }
    refresh(b, seat);
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        if b.player_effect_rosters()
            .any(|(effects, _)| effects.seat_state.get::<Skillful>().is_some())
        {
            // Install the aura after the initial kits and core bonds.
            let h = b.hooks_mut();
            h.on_deploy.on(0, false, |b, i, _| land(b, i));
            // A form switch clears the global buffs and puts them on again.
            h.on_doll_swap.on(0, false, |b, i, _| land(b, i));
            h.on_tick.watch(None, Watch::ALLIES, |b, _| {
                for seat in 0..b.player_effect_rosters().count() {
                    refresh(b, seat);
                }
            });
        }
    });
}
