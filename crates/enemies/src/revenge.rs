use super::helpers::low_hp_buff;
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> f64 {
    a.talent_or("atkup.atk", 0.)
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        if let Some(&attack) = a.config::<f64>() {
            low_hp_buff(b, i, 0.5, "atkPct", attack); // Triggers below half HP.
        }
    }),
    ..Hooks::EMPTY
};
