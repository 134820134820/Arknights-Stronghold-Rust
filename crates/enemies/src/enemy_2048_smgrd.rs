use super::*;

#[derive(Debug)]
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
    tick: Some(|battle, i, ability| {
        let source = &mut battle.actors_mut()[i];
        if !half_second_pulse(source) {
            return;
        }
        let center = source.tile();
        let mut buff = Buff::new(
            "ab:blackFog",
            json!({"aspd": ability.config::<Domain>().unwrap().aspd}),
        );
        buff.left = 0.5 + 0.1;
        for ally in battle.actors_mut() {
            if !ally.is_enemy()
                && !ally.is_device()
                && ally.is_alive()
                && !ally.is_hidden()
                && inside_domain(center, ally.tile())
            {
                ally.put(buff.clone());
            }
        }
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
