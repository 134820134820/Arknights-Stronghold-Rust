use super::{enemy_1363_spnshd_2 as blood_amber, *};
use simcore_engine::engine::HealOptions;

#[derive(Debug)]
pub(super) struct Params {
    block_scale: f64,
    add_on: f64,
    heal_scale: f64,
    amber: blood_amber::BloodAmber,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let block_scale = input.talent_or("DamageUp.scale_ratio", 0.2);
    let heal_scale = input.talent_or("vampire.heal_scale", 2.2);
    Params {
        block_scale,
        add_on: input.talent_or("DamageUp.add_on", 1.),
        heal_scale,
        amber: blood_amber::read(input),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    hit_out: Some(|battle, _, target, ability, event| {
        // enemy_dfello_damge_up ON_CALCULATE_DAMAGE: AssignCurrentBlockNumToBB (TARGET) then AtkScaleUp by
        // |block_cnt x scale_ratio + add_on| (_finalAbs), i.e. on the attack before DEF / RES.
        if event.is_attack {
            let p = ability.config::<Params>().unwrap();
            let blocked = battle.actors()[target].blocked_count() as f64;
            event.amount *= (blocked * p.block_scale + p.add_on).abs();
        }
    }),
    dealt: Some(|battle, i, _, ability, _, amount| {
        let scale = ability.config::<Params>().unwrap().heal_scale;
        if scale > 0. && amount > 0. && battle.actors()[i].is_alive() {
            battle.heal_with_options(i, i, amount * scale, HealOptions::SELF);
        }
    }),
    taken: Some(|battle, _, ability, injury, _| {
        ability
            .config::<Params>()
            .unwrap()
            .amber
            .slow_attacker(battle, injury.source);
    }),
    death: Some(|battle, i, ability, _| {
        ability
            .config::<Params>()
            .unwrap()
            .amber
            .spawn_children(battle, i);
    }),
    ..Hooks::EMPTY
};
