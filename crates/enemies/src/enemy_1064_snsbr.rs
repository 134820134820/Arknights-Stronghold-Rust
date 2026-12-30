use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("atkup.atk_scale", 1.)
}

pub(super) const HOOKS: Hooks = Hooks {
    hit_out: Some(|battle, _, target, ability, damage| {
        if damage.is_attack() && battle.actors()[target].flag(Flag::Freeze) {
            damage.amount *= ability.config::<f64>().unwrap();
        }
    }),
    ..Hooks::EMPTY
};
