use super::*;
#[derive(Debug)]
struct EnemyStatusGrant {
    unit: usize,
    at_root: bool,
    probability: f64,
    status: simcore_model::combat::Status,
    grant: Grant,
}

/// The season uses status 16 for frozen targets
/// and status 33 for frightened targets.
fn watched_status(check_ab_flag: Option<f64>) -> Option<simcore_model::combat::Status> {
    use simcore_model::combat::Status;
    match check_ab_flag.unwrap_or(16.) as i64 {
        16 => Some(Status::Freeze),
        33 => Some(Status::Fear),
        _ => None,
    }
}
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    let Some(status) = watched_status(number(&p["check_ab_flag"])) else {
        return false;
    };
    let grant = if s(&p["garrison_type"]) == "garrison_trigger_buff"
        && s(&p["garrison_trigger_buff_key"]) == "act3autochess_gar_effect_addsp_inrange"
    {
        Grant::Child(s(&p["garrison_trigger_buff_garrison_key"]).into())
    } else if LayerGrant::supports_params(p, false) {
        // The chance is still rolled on entry when the battle disables layer gains.
        if ctx.layer_gains {
            Grant::Layers(LayerGrant::from_context(ctx, effects))
        } else {
            Grant::NoLayers
        }
    } else {
        return false;
    };
    effects.add_seat_hook(EnemyStatusGrant {
        unit: ctx.i,
        at_root: n(&p["at_root"]) == 1.,
        probability: number(&p["prob"]).unwrap_or(1.),
        status,
        grant,
    });
    true
}
pub(super) fn install(h: &mut Hooks) {
    h.on_status_applied
        .on(0, false, |battle, _, target, event, entered| {
            if !entered
                || watched_status(Some(16.)) != Some(event.status)
                    && watched_status(Some(33.)) != Some(event.status)
                || !battle.actors()[target].is_enemy()
            {
                return;
            }
            for seat in 0..battle.player_effect_rosters().count() {
                let Some((effects, roster)) = battle.player_effect_rosters().nth(seat) else {
                    continue;
                };
                let start = roster.start;
                let count = effects
                    .seat_state
                    .get::<Vec<EnemyStatusGrant>>()
                    .map_or(0, Vec::len);
                for index in 0..count {
                    let Some(grant) = battle
                        .field_effects(seat)
                        .seat_state
                        .get::<Vec<EnemyStatusGrant>>()
                        .and_then(|grants| grants.get(index))
                    else {
                        continue;
                    };
                    if grant.status != event.status {
                        continue;
                    }
                    let unit = start + grant.unit;
                    let actor = &battle.actors()[unit];
                    if !actor.is_alive()
                        || actor.is_hidden()
                        || !battle.in_garrison_range(unit, target, grant.at_root)
                    {
                        continue;
                    }
                    let probability = grant.probability;
                    let action = grant.grant.clone();
                    if battle.rng_draw() < probability {
                        action.fire(battle, unit);
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_model::combat::Status;

    // status flag 33 is fear, 16 is freeze
    #[test]
    fn check_ab_flag_selects_the_status() {
        assert_eq!(watched_status(Some(33.)), Some(Status::Fear));
        assert_eq!(watched_status(Some(16.)), Some(Status::Freeze));
        assert_eq!(watched_status(None), Some(Status::Freeze));
        assert_eq!(watched_status(Some(0.)), None);
    }
}
