use super::helpers::elem;
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    pub(super) ratio: f64,
    pub(super) element: &'static str,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let (element, key) = match input.record["element"].as_str() {
        Some("neural") => ("neural", "epdamage.attack@ep_damage_ratio"),
        Some("apoptosis") => ("apoptosis", "epdamage.attack@ep_damage_ratio"),
        Some("erosion") => ("erosion", "EpDamage.attack@ep_damage_ratio"),
        _ => ("burn", "EpDamage.attack@ep_damage_ratio"),
    };
    let key = input.record["ratioKey"].as_str().unwrap_or(key);
    Params {
        ratio: input.talent_or(key, 0.),
        element,
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    dealt: Some(dealt),
    ..Hooks::EMPTY
};

fn dealt(
    battle: &mut Battle,
    source: usize,
    target: usize,
    ability: &EnemyAbility,
    _: &DamageEvent,
    _: f64,
) {
    let Some(&Params { ratio, element }) = ability.config::<Params>() else {
        return;
    };
    apply(battle, source, target, Params { ratio, element });
}

// Fill this gauge from the attacker's current ATK.
pub(super) fn apply(
    battle: &mut Battle,
    source: usize,
    target: usize,
    Params { ratio, element }: Params,
) {
    let amount = battle.actors()[source].attack() * ratio;
    elem(battle, source, target, amount, element);
}
