use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) enum Params {
    Defense { radius: f64, amount: f64 },
    Resistance { amount: f64 },
    // 炫目刀技厨师 enemy_10229_agactr_2 (no fid3 kit): AuraAttributeUp.range_radius 2.5, .magic_resistance 25,
    // .attack_speed 50; handbook 「使自身周围一定范围内地面敌人的攻击速度和法术抗性提升」. Prefab ability, no template:
    // [ASSUMED] the same 0.5 s pulse, flat adds, the holder excluded, as the other stat auras.
    Chef { radius: f64, res: f64, aspd: f64 },
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    if input.record["key"] == "enemy_10229_agactr_2" {
        Params::Chef {
            radius: input.talent_or("AuraAttributeUp.range_radius", 2.5),
            res: input.talent_or("AuraAttributeUp.magic_resistance", 0.),
            aspd: input.talent_or("AuraAttributeUp.attack_speed", 0.),
        }
    } else if input.record["key"] == "enemy_1017_defdrn" {
        Params::Defense {
            radius: input.talent_or("defup.range_radius", 2.5),
            amount: input.talent_or("defup.def", 0.),
        }
    } else {
        Params::Resistance {
            amount: input.talent_or("magdef_add.magic_resistance", 0.),
        }
    }
}

#[derive(Debug)]
struct AuraRadius(f64);

fn chef_key(source: usize) -> String {
    format!("ab:agactr:{}", source + 1)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        if matches!(ability.config::<Params>(), Some(Params::Chef { .. })) {
            super::helpers::drop_aura_on_departure(battle, i, chef_key);
        }
        let actor = battle.actor_mut(i);
        if matches!(ability.config::<Params>(), Some(Params::Resistance { .. })) {
            let range = actor.enemy_definition().unwrap().range_radius;
            actor
                .content_mut()
                .insert(AuraRadius(if range == 0. { 2.5 } else { range }));
        }
    }),
    tick: Some(tick),
    ..Hooks::EMPTY
};

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(params) = ability.config::<Params>() else {
        return;
    };
    let actor = &mut battle.actors_mut()[source];
    // defdrn / mrfly carry a SilenceableTalent; the chef's AuraAttributeUp is a plain Talent (silence does not stop it).
    let silenceable = !matches!(*params, Params::Chef { .. });
    if (silenceable && actor.flag(Flag::Silence)) || !half_second_pulse(actor) {
        return;
    }
    let (x, y) = actor.position();
    let chef_key;
    let (radius, key, mods) = match *params {
        Params::Defense { radius, amount } => (radius, "ab:defdrn", json!({"defFlat": amount})),
        Params::Resistance { amount } => {
            let radius = actor.content().get::<AuraRadius>().unwrap().0;
            (radius, "ab:mrfly", json!({"resFlat": amount}))
        }
        Params::Chef { radius, res, aspd } => {
            chef_key = self::chef_key(source);
            (
                radius,
                chef_key.as_str(),
                json!({"resFlat": res, "aspd": aspd}),
            )
        }
    };
    let chef = matches!(*params, Params::Chef { .. });
    let mut buff = Buff::new(key, mods);
    buff.left = 0.5 + 0.1;
    for (target, actor) in battle.actors_mut().iter_mut().enumerate() {
        if target == source || !actor.is_enemy() || !actor.is_alive() {
            continue;
        }
        if !actor.is_hidden() && !(chef && actor.is_flying()) && actor.body_near(x, y, radius) {
            actor.put(buff.clone());
        } else if chef {
            actor.remove(key);
        }
    }
}
