use super::helpers::taunt;
use super::*;
#[derive(Debug)]
pub(super) struct Params {
    taunt: f64,
    shield: Option<(f64, f64, f64)>,
}
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    if a.key == "enemy_10127_rkmbst_2" {
        Params {
            taunt: 1.,
            shield: Some((
                1. - a.talent_or("M0Shield.damage_resistance", 0.),
                a.talent_or("M0Shield.attack_speed", 0.),
                a.talent_or("M0Shield.init_shield_hp_ratio", 0.),
            )),
        }
    } else {
        Params {
            taunt: a.talent_or("taunt.taunt_level", 0.),
            shield: None,
        }
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, a| {
        let e = battle.actor_mut(i);
        let p = a.config::<Params>().unwrap();
        taunt(e, p.taunt);
        if let Some((mul, aspd, ratio)) = p.shield {
            let mut f = Buff::new("ab:m0", json!({"dmgTakenMul":mul,"aspd":aspd}));
            f.persist = true;
            e.put(f);
            let hp = e.effective_max_hp() * ratio;
            if hp > 0. {
                let mut f = Buff::new("ab:m0barrier", Value::Null);
                f.persist = true;
                f.set_absorption(hp);
                e.put(f);
            }
        }
    }),
    ..Hooks::EMPTY
};
