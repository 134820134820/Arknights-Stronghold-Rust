use super::*;
#[derive(Debug)]
struct BurstGrant {
    unit: usize,
    around: bool,
    grant: Grant,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        id, p, layer_gains, ..
    } = *ctx;
    let around = match id {
        "garrison_38_a" | "garrison_38_b" => true,
        "garrison_41_a" | "garrison_41_b" => false,
        _ => return false,
    };
    // These rows have no explicit prob field so probPasses consumes no RNG draw.
    if !p["prob"].is_null() {
        return false;
    }
    if !layer_gains {
        return true;
    }
    let Some(grant) = Grant::read(ctx, effects, true) else {
        return false;
    };
    effects.add_seat_hook(BurstGrant {
        unit: ctx.i,
        around,
        grant,
    });
    true
}
pub(super) fn install(h: &mut Hooks) {
    // installContent installs carrier talents before the garrison listeners.
    h.on_element_burst.on(-1, false, |b, _, _, target, _| {
        if !b.actors()[target].is_enemy() {
            return;
        }
        // Seat by seat (a leader field holds two players), each rule with its own carrier.
        for seat in 0..b.player_effect_rosters().count() {
            let start = b.player_effect_roster(seat).1.start;
            for index in 0..b.field_effects(seat).seat_hooks::<BurstGrant>().len() {
                let t = &b.field_effects(seat).seat_hooks::<BurstGrant>()[index];
                let around = t.around;
                let unit = start + t.unit;
                let grant = t.grant.clone();
                if b.actors()[unit].alive
                    && (if around {
                        b.inside_range(unit, target, AROUND_8)
                    } else {
                        b.in_current_range(unit, target)
                    })
                {
                    grant.fire(b, unit);
                }
            }
        }
    });
}
