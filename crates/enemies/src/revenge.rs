use super::helpers::low_hp_buff;
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> f64 {
    a.talent_or("atkup.atk", 0.)
}
pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|b, i, a, _, _| {
        if let Some(&attack) = a.config::<f64>() {
            low_hp_buff(b.actor_mut(i), 0.5, attack);
        }
    }),
    ..Hooks::EMPTY
};
