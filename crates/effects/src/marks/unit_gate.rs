use super::*;

#[derive(Debug)]
struct HandOver(usize);

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    if let Some(unit) = ctx.unit() {
        effects.add_seat_hook(HandOver(unit));
    }
    Ok(())
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_roster_setup.on(0, true, |battle| {
        if has_seat_hooks::<HandOver>(battle) {
            battle.hooks_mut().on_damage_landing.on(-100, false, |battle, target, _, _| {
                if battle.owner_effects(target).is_some_and(|(effects, local)| {
                    effects.seat_hooks::<HandOver>().iter().any(|mark| mark.0 == local)
                }) {
                    battle.hand_over(target);
                }
            });
        }
    });
}
