use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct Stacks {
    unit: usize,
    key: String,
    attack: f64,
    probability: f64,
    cap: usize,
    count: usize,
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    effects.add_seat_hook(Stacks {
        unit: i,
        key: format!("{tag}:stacks"),
        attack: n(&p["atk"]),
        probability: number(&p["prob"]).unwrap_or(1.0),
        cap: number(&p["atk_buff_cnt"]).unwrap_or(10.0).floor().max(1.0) as usize,
        count: 0,
    });
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| {
        // Grant the ATK stack as the skill
        // opens so even damage dealt immediately
        // on activation uses the new ATK.
        b.hooks_mut()
            .on_skill_open
            .on(1000, false, |b, unit, skill| {
                if crate::cast_succeeds(skill) {
                    stack_on_skill(b, unit);
                }
            });
    });
}

fn stack_on_skill(battle: &mut Battle, unit: usize) {
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    let count = effects.seat_hooks::<Stacks>().len();
    let seat = battle.field_slot(unit);
    for index in 0..count {
        let stacks = &battle.field_effects(seat).seat_hooks::<Stacks>()[index];
        if stacks.unit != local || stacks.count >= stacks.cap {
            continue;
        }
        let p = stacks.probability;
        if p <= 0.0 || (p < 1.0 && battle.rng_draw() >= p) {
            continue;
        }
        let stacks = &mut battle.field_effects_mut(seat).seat_hooks_mut::<Stacks>()[index];
        stacks.count += 1;
        let mods = modifiers(stacks.attack * stacks.count as f64, 0.0, 0.0);
        let mut buff = Buff::new(&stacks.key, Value::Object(mods));
        buff.persist = true;
        battle.actor_mut(unit).put(buff);
    }
}
