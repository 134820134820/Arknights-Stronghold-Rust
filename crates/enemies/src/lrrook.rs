use super::*;
use simcore_engine::engine::{DamageEvent, hooks::HpDamage};
use simcore_model::math::hypot;

const SHARE_TAG: &str = "chalice";

#[derive(Clone, Copy, Debug)]
pub(super) struct Chalice {
    keep: f64,
    radius: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Chalice {
    Chalice {
        keep: input.talent_or("takeDmg.damage_scale", 0.),
        radius: input.talent_or("takeDmg.range_radius", 1.7),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    // The low priority shares damage only after the other HP guards have run.
    spawn: Some(|battle, owner, _| {
        battle
            .hooks_mut()
            .on_hp_damage
            .on_owned(owner, -3000, false, chalice_share);
    }),
    ..Hooks::EMPTY
};

fn chalice_share(battle: &mut Battle, target: usize, damage: &DamageEvent, hp: &mut HpDamage) {
    let Some(chalice) = battle.hook_owner() else {
        return;
    };
    let carrier = &battle.actors()[chalice];
    let victim = &battle.actors()[target];
    if chalice == target
        || !carrier.alive
        || !victim.is_enemy()
        || victim.is_flying()
        || hp.amount <= 0.
        || damage.cancel
        || damage.kind == DamageType::Element
        || damage.tags.contains(&SHARE_TAG)
        // Executions are not shared.
        || damage.tags.contains(&"execute")
    {
        return;
    }
    let Some(config) = carrier.enemy_ability().and_then(|a| a.config::<Chalice>()) else {
        return;
    };
    let (x, y) = carrier.position();
    let (tx, ty) = victim.position();
    if config.keep <= 0. || hypot(x - tx, y - ty) > config.radius {
        return;
    }
    let source = damage.source;
    let credit = source.or(damage.credit);
    let killer = damage.killer;
    // The share is reserved only once per event and keeps attribution for source-less damage.
    hp.reserve(1. - config.keep, SHARE_TAG, move |battle, amount, tags| {
        let mut shared = DamageEvent::new(source, DamageType::True, amount);
        shared.credit = credit;
        shared.killer = killer;
        shared.can_dodge = false;
        shared.tags = tags.to_vec();
        battle.deal_damage(chalice, shared);
    });
}
