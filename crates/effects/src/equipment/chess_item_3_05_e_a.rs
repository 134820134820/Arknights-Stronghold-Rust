use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Clone, Debug)]
struct Front {
    unit: usize,
    key: String,
    hp: f64,
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let hp = n(&p["init_max_hp"]);
    if hp != 0.0 {
        push(
            &mut effects.buffs[i],
            format!("{tag}:hp"),
            modifiers(0.0, 0.0, hp),
        );
    }
    let extra = n(&p["ex_max_hp"]);
    if extra != 0.0 {
        effects.add_seat_hook(Front {
            unit: i,
            key: format!("{tag}:front"),
            hp: extra,
        });
    }
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    let key = format!("{tag}:front");
    scope.track(unit, &key);
    let hp = n(&p["ex_max_hp"]);
    if hp != 0. {
        refresh(b, unit, &key, hp, front_occupied(b, unit, false));
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| {
        b.hooks_mut().on_deploy.on(0, false, deploy);
    });
}

fn deploy(battle: &mut Battle, unit: usize, initial: bool) {
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    let items: Vec<_> = effects
        .seat_hooks::<Front>()
        .iter()
        .filter(|item| item.unit == local)
        .cloned()
        .collect();
    for front in items {
        refresh(
            battle,
            unit,
            &front.key,
            front.hp,
            front_occupied(battle, unit, initial),
        );
    }
}

fn front_occupied(b: &Battle, unit: usize, initial: bool) -> bool {
    let actor = &b.actors()[unit];
    let (row, col) = actor.tile();
    let tile = match actor.dir.as_str() {
        "UP" => (row + 1, col),
        "DOWN" => (row - 1, col),
        "LEFT" => (row, col - 1),
        _ => (row, col + 1),
    };
    b.deployment_members(initial)
        .any(|(i, a)| i != unit && if initial { a.home_tile() } else { a.tile() } == tile)
}

fn refresh(b: &mut Battle, unit: usize, key: &str, hp: f64, occupied: bool) {
    if occupied {
        b.actor_mut(unit).remove(key);
    } else {
        let buff = Buff::new(key, Value::Object(modifiers(0., 0., hp)));
        b.actor_mut(unit).put(buff);
    }
}
