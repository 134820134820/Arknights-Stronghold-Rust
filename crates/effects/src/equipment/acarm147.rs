use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Clone, Debug)]
pub(super) struct Cell {
    unit: usize,
    key: String,
    hp: f64,
    def: f64,
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let block = n(&p["block_cnt"]);
    if block != 0.0 {
        let mods = Map::from_iter([("blockCnt".into(), json!(block))]);
        push(&mut effects.buffs[i], format!("{tag}:block"), mods);
    }
    let (hp, def) = (n(&p["hp_cell"]), n(&p["def_cell"]));
    if hp != 0.0 || def != 0.0 {
        effects.add_seat_hook(EquipmentTimer::BlockCell(Cell {
            unit: i,
            key: format!("{tag}:cell"),
            hp,
            def,
        }));
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        let timers: Vec<_> = battle
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects
                    .seat_hooks::<EquipmentTimer>()
                    .iter()
                    .cloned()
                    .map(move |timer| (roster.start, timer))
            })
            .collect();
        let scope = shadow::ItemScope::default();
        for (start, timer) in timers {
            match timer {
                EquipmentTimer::FirstAid(mut kit) => {
                    kit.unit += start;
                    kit.start(battle, &scope);
                }
                EquipmentTimer::BlockCell(mut cell) => {
                    cell.unit += start;
                    cell.start(battle, &scope);
                }
            }
        }
    });
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    let block = n(&p["block_cnt"]);
    if block != 0. {
        let mut buff = Buff::new(&format!("{tag}:block"), json!({"blockCnt":block}));
        buff.persist = true;
        scope.buff(b, unit, buff);
    }
    let (hp, def) = (n(&p["hp_cell"]), n(&p["def_cell"]));
    if hp != 0. || def != 0. {
        Cell {
            unit,
            key: format!("{tag}:cell"),
            hp,
            def,
        }
        .start(b, scope);
    }
}

impl Cell {
    fn start(self, battle: &mut Battle, scope: &shadow::ItemScope) {
        scope.every(battle, self.unit, 0.5, true, move |battle, scope| {
            self.refresh(battle, scope)
        });
    }

    fn refresh(&self, battle: &mut Battle, scope: &shadow::ItemScope) {
        let actor = battle.actor_mut(self.unit);
        let count = actor.blocked_count() as f64;
        if !actor.is_alive() || count == 0. {
            actor.remove(&self.key);
            return;
        }
        let mut buff = Buff::new(
            &self.key,
            Value::Object(modifiers(0., self.def * count, self.hp * count)),
        );
        buff.persist = true;
        scope.buff(battle, self.unit, buff);
    }
}
