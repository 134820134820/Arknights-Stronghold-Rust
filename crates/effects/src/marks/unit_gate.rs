use super::*;
use simcore_engine::engine::Battle;

#[derive(Debug)]
struct ReserveMark {
    unit: usize,
    reserve: Option<usize>,
    used: bool,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    if let Some(unit) = ctx.unit() {
        let reserve = list(&ctx.player["units"]).iter().position(|input| {
            !input["commandReserveFor"].is_null() && input["commandReserveFor"] == ctx.mark["uid"]
        });
        effects.add_seat_hook(ReserveMark {
            unit,
            reserve,
            used: false,
        });
    }
    Ok(())
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_roster_setup.on(0, true, |battle| {
        if has_seat_hooks::<ReserveMark>(battle) {
            battle
                .hooks_mut()
                .on_damage_taken
                .on(-100, false, |battle, target, _, amount| {
                    if amount > 0.0 {
                        knock_out(battle, target);
                    }
                });
        }
    });
}

fn knock_out(battle: &mut Battle, target: usize) {
    let Some((effects, local)) = battle.owner_effects(target) else {
        return;
    };
    let seat = battle.field_slot(target);
    for i in 0..effects.seat_hooks::<ReserveMark>().len() {
        let mark = &mut battle
            .field_effects_mut(seat)
            .seat_hooks_mut::<ReserveMark>()[i];
        if mark.unit == local && !mark.used {
            // Consume the mark before the exit can run other handlers.
            mark.used = true;
            // The lethal effect requires a bench operator to switch in. With no
            // eligible replacement, the current operator survives this effect.
            let Some(reserve) = mark.reserve else {
                continue;
            };
            battle.knock_out(target);
            battle.deploy_command_reserve(target, target - local + reserve);
        }
    }
}
