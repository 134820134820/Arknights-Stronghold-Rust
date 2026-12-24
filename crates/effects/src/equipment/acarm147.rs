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
    hooks.on_effect_setup.on(0, true, |battle| start(battle, Landing::Opening));
}

pub(super) fn start(battle: &mut Battle, landing: Landing) {
    let scope = shadow::ItemScope::default();
    let timers = landing.items::<EquipmentTimer>(battle, |timer| match timer {
        EquipmentTimer::FirstAid(kit) => kit.unit,
        EquipmentTimer::BlockCell(cell) => cell.unit,
    });
    for (unit, timer) in timers {
        match timer {
            EquipmentTimer::FirstAid(mut kit) => {
                kit.unit = unit;
                kit.start(battle, &scope);
            }
            EquipmentTimer::BlockCell(cell) => Cell { unit, ..cell }.start(battle, &scope),
        }
    }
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
        scope.track(self.unit, &self.key);
        scope.hold(battle, self.unit, move |battle, _| self.refresh(battle));
    }

    fn refresh(&self, battle: &mut Battle) {
        let actor = &battle.actors()[self.unit];
        let count = actor.blocked_count() as f64;
        let mods = (actor.is_alive() && count > 0.)
            .then(|| Value::Object(modifiers(0., self.def * count, self.hp * count)));
        battle.hold_own(self.unit, &self.key, mods);
    }
}
