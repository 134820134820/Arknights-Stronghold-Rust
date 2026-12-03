use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    res: f64,
    pub(super) radius: f64,
    ally_radius: f64,
    aspd: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        ally_radius: num(input.record, "allyRadius", 1.4),
        res: input.talent_or("refracting.magic_resistance", 0.),
        radius: input.talent_or("traitAbility.range_radius", 1.1),
        aspd: input.talent_or("traitAbility.attack_speed", 0.),
    }
}

pub(super) fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&Params {
        radius,
        aspd,
        ally_radius,
        ..
    }) = ability.config::<Params>()
    else {
        return;
    };
    let a = &mut battle.actors_mut()[i];
    if !half_second_pulse(a) {
        return;
    }
    let (x, y) = a.position();
    let inside = |b: &Actor| b.is_alive() && !b.is_hidden() && b.body_near(x, y, radius);
    if !battle.actors().iter().any(|e| {
        e.key().contains("enemy_1175_dushdo")
            && e.is_alive()
            && !e.is_hidden()
            && e.body_near(x, y, ally_radius)
    }) {
        return;
    }
    for b in battle.actors_mut() {
        if inside(b) && b.is_ally_aura_target() {
            let mut f = Buff::new("ab:forceField", json!({"aspd":aspd}));
            f.left = 0.6;
            b.put(f);
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    before_tick: Some(before_tick),
    ..Hooks::EMPTY
};

fn before_tick(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(c) = ability.config::<Params>() {
        refraction::update(actor, c.res);
    }
}
