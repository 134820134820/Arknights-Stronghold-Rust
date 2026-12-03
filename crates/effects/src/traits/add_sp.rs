use super::*;
use simcore_engine::engine::Battle;
use simcore_engine::engine::{SpGainOptions, SpSource};
/// addsp_inrange child on the carrier tile or the tile directly ahead.
#[derive(Debug)]
struct SpPayload {
    unit: usize,
    id: String,
    sp: f64,
    front: bool,
}
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let range = s(&ctx.p["range_id"]);
    if !matches!(range, "0-1" | "1-5") || !s(&ctx.p["bond_id"]).is_empty() {
        return false;
    }
    effects.add_seat_hook(SpPayload {
        unit: ctx.i,
        id: ctx.id.into(),
        sp: n(&ctx.p["sp"]),
        front: range == "1-5",
    });
    true
}
pub(super) fn fire(b: &mut Battle, unit: usize, child: &str) {
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let Some(payload) = effects
        .seat_state
        .get::<Vec<SpPayload>>()
        .and_then(|payloads| {
            payloads
                .iter()
                .find(|c| c.unit == local && c.id == child && c.sp > 0.0)
        })
    else {
        return;
    };
    let sp = payload.sp;
    if payload.front {
        let targets: Vec<_> = b
            .deployment_members(false)
            .filter(|(i, _)| {
                b.field_slot(unit) == b.field_slot(*i) && b.inside_range(unit, *i, &[[0, 1]])
            })
            .map(|(i, _)| i)
            .collect();
        for target in targets {
            b.gain_skill_points(target, sp, SpSource::Garrison, SpGainOptions::default());
        }
    } else if b.actors()[unit].alive {
        b.gain_skill_points(unit, sp, SpSource::Garrison, SpGainOptions::default());
    }
}
