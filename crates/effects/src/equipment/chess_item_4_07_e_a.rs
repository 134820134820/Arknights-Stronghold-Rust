use super::*;
use simcore_engine::engine::{Buff, HealOptions};

#[derive(Clone, Copy, Debug)]
struct Drone {
    unit: usize,
    probability: f64,
    cap: i32,
}

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    if let Some(p) = p {
        effects.add_seat_hook(Drone {
            unit: i,
            probability: n(&p["prob"]),
            cap: number(&p["max_stack_cnt"]).unwrap_or(1.0).floor().max(1.0) as i32,
        });
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_heal.on(
        0,
        false,
        |battle, source, target, amount, options: HealOptions| {
            let Some(source) = source else { return };
            if options.regen || options.self_heal || *amount <= 0.0 {
                return;
            }
            let key = "item:shield_drone";
            let Some((effects, local)) = battle.owner_effects(source) else {
                return;
            };
            for drone in effects.seat_hooks::<Drone>().to_vec() {
                if drone.unit != local {
                    continue;
                }
                let actor = &battle.actors()[target];
                let have = actor
                    .buffs
                    .iter()
                    .find(|b| b.key == key)
                    .map_or(0, |b| b.shield);
                let p = drone.probability;
                if have >= drone.cap || p <= 0.0 || (p < 1.0 && battle.rng_draw() >= p) {
                    continue;
                }
                if battle.actors()[target].alive {
                    let mut buff = Buff::new(key, Value::Null);
                    buff.shield = have + 1;
                    battle.actor_mut(target).put(buff);
                }
            }
        },
    );
}
