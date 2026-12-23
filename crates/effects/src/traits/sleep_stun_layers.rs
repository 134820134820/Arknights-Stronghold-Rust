use super::*;
const BEHIND: &[[i32; 2]] = &[[0, -1]];

#[derive(Debug)]
struct SleepStunGrant {
    unit: usize,
    grant: usize,
    self_bonds: bool,
    behind: bool,
}
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let (p, i) = (ctx.p, ctx.i);
    let (self_bonds, behind) = match s(&p["bond_type"]) {
        "bond_self" => (true, false),
        // Range b-4 is the tile behind only. The carrier's own bonds come from its separate `bond_self` row
        // (「自身及身后一格」 is split into two rows), so counting the carrier here would pay it twice.
        "bond_allinrange" if s(&p["bond_range_id"]) == "b-4" => (false, true),
        _ => return false,
    };
    if s(&p["range_id"]) != "x-4"
        || s(&p["garrison_type"]) != "garrison_add_bond"
        || s(&p["bond_add_type"]) != "by_count"
        || !s(&p["conditionkey"]).is_empty()
    {
        return false;
    }
    // Nothing to do on fields that disable layer gains.
    if !ctx.layer_gains {
        return true;
    }
    let grant = LayerGrant::from_context(ctx, effects);
    effects.add_seat_hook(SleepStunGrant {
        unit: i,
        grant,
        self_bonds,
        behind,
    });
    true
}
/// Entering sleep and entering stun trigger independently.
/// Reapplying a status that is already active does not trigger it again.
fn triggers(status: simcore_model::combat::Status) -> bool {
    use simcore_model::combat::Status;
    matches!(status, Status::Stun | Status::Sleep)
}

/// After a trigger, that carrier cannot trigger again on the
/// same unit for 0.05 s. Each carrier has a separate cooldown.
#[derive(Debug, Default)]
struct InvalidUntil(std::collections::HashMap<usize, f64>);

const INVALID_DURATION: f64 = 0.05;

impl InvalidUntil {
    fn claim(&mut self, grant: usize, now: f64) -> bool {
        if self.0.get(&grant).is_some_and(|until| now + 1e-9 < *until) {
            return false;
        }
        self.0.insert(grant, now + INVALID_DURATION);
        true
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_status_applied
        .on(0, false, |battle, _, target, event, entered| {
            let actor = &battle.actors()[target];
            if !entered || !triggers(event.status) || actor.is_summon() || actor.is_device() {
                return;
            }
            // Seat by seat (a leader field holds two players), each rule with its own carrier.
            let mut rules = Vec::new();
            for seat in 0..battle.player_effect_rosters().count() {
                let start = battle.player_effect_roster(seat).1.start;
                let count = battle.field_effects(seat).seat_hooks::<SleepStunGrant>().len();
                rules.extend((0..count).map(|index| (seat, start, index)));
            }
            for (claim_key, (seat, start, hook)) in rules.into_iter().enumerate() {
                let grant = &battle.field_effects(seat).seat_hooks::<SleepStunGrant>()[hook];
                let grant_index = claim_key;
                let unit = start + grant.unit;
                let holder = &battle.actors()[unit];
                if !holder.is_alive()
                    || holder.is_hidden()
                    || !battle.inside_range(unit, target, AROUND_8)
                {
                    continue;
                }
                let mut bonds = Vec::new();
                if grant.self_bonds {
                    bonds.extend(holder.bonds.iter().cloned());
                }
                if grant.behind {
                    for (i, ally) in battle.actors().iter().enumerate() {
                        if i != unit
                            && ally.is_alive()
                            && !ally.is_hidden()
                            && !ally.is_enemy()
                            && !ally.is_device()
                            && !ally.is_summon()
                            && battle.inside_range(unit, i, BEHIND)
                        {
                            bonds.extend(ally.bonds.iter().cloned());
                        }
                    }
                }
                let index = grant.grant;
                let now = battle.time();
                let invalid = battle
                    .actor_mut(target)
                    .content_mut()
                    .get_or_default::<InvalidUntil>();
                if !invalid.claim(grant_index, now) {
                    continue;
                }
                LayerGrant::give(battle, index, unit, Some(bonds));
            }
        });
}
