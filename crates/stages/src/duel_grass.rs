// Terrain entry and blocking determine whether the grass conceals the unit.
use super::*;

const KEY: &str = "terrain:duelGrass";

struct DuelGrass {
    restore: f64,
}

pub(super) fn build(data: &Value) -> Box<dyn Rule> {
    Box::new(DuelGrass {
        restore: number(&data["stageSpecial"]["duelGrass"]["enemyStealthRestoreSec"]).unwrap_or(0.),
    })
}

impl Rule for DuelGrass {
    fn enter(&self, actor: &mut Actor, _now: f64) {
        let mut buff = Buff::new(KEY, Value::Null);
        buff.flags = json!({"stealth":true});
        buff.stealth_restore = self.restore;
        actor.put(buff);
    }

    fn leave(&self, actor: &mut Actor) {
        actor.remove(KEY);
    }

}
