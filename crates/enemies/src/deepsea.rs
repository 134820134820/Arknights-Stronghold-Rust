use super::*;
use simcore_engine::engine::{AttackType, DamageEvent};
#[derive(Clone, Debug)]
pub(super) enum Params {
    Diver(f64),
    Sailor(f64, strike_stun::StrikeStun),
}
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    if a.key == "enemy_1158_divman" {
        Params::Diver(a.talent_or("Swim.atk", 0.))
    } else {
        Params::Sailor(a.talent_or("Drown.damage", 0.), strike_stun::read(a))
    }
}
#[derive(Default, Debug)]
struct Water {
    elapsed: f64,
    wet: bool,
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, a| EnemyAttackProfile {
        no_air_targets: matches!(a.config::<Params>(), Some(Params::Diver(_))),
        ..Default::default()
    }),
    incoming: Some(|b, i, a, d| {
        if matches!(a.config::<Params>(), Some(Params::Diver(_)))
            && b.actors()[i]
                .content()
                .get::<Water>()
                .is_some_and(|v| v.wet)
            && d.tags.iter().any(|&t| t == "deepsea" || t == "drown")
        {
            d.cancel = true;
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let dt = b.dt();
        let wet = b.in_deep_water(i);
        let e = b.actor_mut(i);
        let water = e.content_mut().get_or_default::<Water>();
        water.elapsed += dt;
        if water.elapsed < 0.25 - 1e-9 {
            return;
        }
        water.elapsed -= 0.25;
        let old = std::mem::replace(&mut water.wet, wet);
        match *a.config::<Params>().unwrap() {
            Params::Diver(atk) => {
                if wet && !old {
                    let mut f = Buff::new("ab:swim", json!({"atkPct":atk}));
                    f.flags = json!({"stealth":true});
                    e.put(f);
                    // It swims while in the sea.
                    e.switch_enemy_mode(1);
                } else if old && !wet {
                    e.remove("ab:swim");
                    e.switch_enemy_mode(0);
                }
                if wet {
                    e.remove("terrain:deepsea");
                }
            }
            Params::Sailor(damage, _) if wet && damage > 0. => {
                let mut d = DamageEvent::new(None, DamageType::True, damage * 0.25);
                d.tags = vec!["dot", "periodic", "drown"];
                d.no_sp = true;
                d.attack_type = AttackType::Buff;
                b.deal_damage(i, d);
            }
            _ => {}
        }
    }),
    attack_turn: Some(|b, i, a, own_only| {
        if !own_only && let Some(Params::Sailor(_, stun)) = a.config::<Params>() {
            skill_sp::ChargedStrike::choose(b.actor_mut(i), stun.cost);
        }
        None
    }),
    after_attack: Some(|b, i, a, t| {
        if let Some(Params::Sailor(_, stun)) = a.config::<Params>() {
            strike_stun::apply(b, i, *stun, t);
        }
    }),
    ..Hooks::EMPTY
};
