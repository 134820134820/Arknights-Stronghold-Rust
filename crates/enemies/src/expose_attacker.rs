use super::helpers::expose;
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64) {
    (
        a.talent_or("Expose.weak[limit]", 0.),
        a.talent_or("Expose.damage_scale", 1.),
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|b, i, ab, hit, _| {
        let Some(j) = hit.source else {
            return;
        };
        if b.actors()[i].flag(Flag::Silence) {
            return;
        }
        let (duration, scale) = *ab.config::<(f64, f64)>().unwrap();
        let a = b.actor_mut(j);
        if !a.is_enemy() && !a.is_device() {
            expose(a, duration, scale);
        }
    }),
    ..Hooks::EMPTY
};
