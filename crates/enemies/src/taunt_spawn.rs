// Enemies that spawn with a taunt level, one of them behind a shield. Only a marked source could wear
// that shield down, and no unit of this mode carries the mark, so the shield never breaks and its
// breaking is not modelled.
use super::helpers::taunt;
use super::*;
#[derive(Clone, Debug)]
pub(super) struct Params {
    taunt: f64,
    shield: Option<(f64, f64)>,
}
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    if a.key == "enemy_10127_rkmbst_2" {
        Params {
            taunt: 1.,
            shield: Some((
                1. - a.talent_or("M0Shield.damage_resistance", 0.),
                a.talent_or("M0Shield.attack_speed", 0.),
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
        if let Some((mul, aspd)) = p.shield {
            // The shield reduces physical and arts damage; true damage passes in full.
            let mut f = Buff::new("ab:m0", json!({"physTakenMul":mul,"artsTakenMul":mul,"aspd":aspd}));
            f.persist = true;
            e.put(f);
        }
    }),
    ..Hooks::EMPTY
};
