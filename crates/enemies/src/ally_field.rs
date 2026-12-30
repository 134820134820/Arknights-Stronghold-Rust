use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    res: f64,
    radius: f64,
    aspd: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        res: input.talent_or("refracting.magic_resistance", 0.),
        radius: input.talent_or("traitAbility.range_radius", 1.1),
        aspd: input.talent_or("traitAbility.attack_speed", 0.),
    }
}

const PARTNER_RADIUS: f64 = 1.4;

/// Whether the partner aura of `actor` reaches (x, y).
pub(super) fn in_partner_range(actor: &Actor, x: f64, y: f64) -> bool {
    actor.is_alive() && !actor.is_hidden() && actor.overlaps_circle(x, y, PARTNER_RADIUS)
}

fn spawn(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&Params { radius, aspd, .. }) = ability.config::<Params>() else {
        return;
    };
    battle.hold_aura_on(i, Watch::ANYONE | Watch::PLACES, move |b| {
        let a = &b.actors()[i];
        let (x, y) = a.position();
        let up = a.is_alive()
            && !a.is_hidden()
            && b.actors().iter().any(|e| {
                matches!(e.key(), "enemy_1175_dushdo" | "enemy_1175_dushdo_2")
                    && in_partner_range(e, x, y)
            });
        let all = 0..b.actors().len();
        b.lease_strongest(
            all,
            "ab:forceField",
            i,
            aspd,
            |b, j| {
                let a = &b.actors()[j];
                up && a.is_default_ally() && a.is_alive() && !a.is_hidden() && a.overlaps_circle(x, y, radius)
            },
            |_, _| json!({"aspd":aspd}),
        );
    });
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(spawn),
    before_tick: Some(before_tick),
    ..Hooks::EMPTY
};

fn before_tick(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(c) = ability.config::<Params>() {
        refraction::update(actor, c.res, false);
    }
}
