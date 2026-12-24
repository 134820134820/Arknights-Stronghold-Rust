use super::*;

#[derive(Clone, Debug)]
pub(super) struct Domain {
    aspd: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Domain {
    Domain {
        aspd: input.talent_or("BlackFog.attack_speed", 0.),
        scale: input.talent_or("DamageUp.atk_scale", 1.),
    }
}

fn inside_domain(center: (i32, i32), tile: (i32, i32)) -> bool {
    (center.0 - tile.0).abs().max((center.1 - tile.1).abs()) <= 1
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let aspd = ability.config::<Domain>().unwrap().aspd;
        battle.hold_aura_on(i, Watch::ANYONE, move |b| {
            let source = &b.actors()[i];
            let (up, center) = (source.is_alive() && !source.is_hidden(), source.tile());
            let all = 0..b.actors().len();
            b.lease_strongest(
                all,
                "ab:blackFog",
                i,
                aspd,
                |b, j| {
                    let ally = &b.actors()[j];
                    up && !ally.is_enemy()
                        && !ally.is_device()
                        && ally.is_alive()
                        && !ally.is_hidden()
                        && inside_domain(center, ally.tile())
                },
                |_, _| json!({"aspd": aspd}),
            );
        });
    }),
    hit_out: Some(|battle, i, j, ability, damage| {
        let actors = battle.actors();
        if damage.is_attack
            && !actors[j].is_enemy()
            && inside_domain(actors[i].tile(), actors[j].tile())
        {
            damage.amount *= ability.config::<Domain>().unwrap().scale;
        }
    }),
    ..Hooks::EMPTY
};
