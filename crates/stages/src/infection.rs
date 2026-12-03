use super::*;

const KEY: &str = "terrain:infection";

struct Infection {
    damage: f64,
    aspd: f64,
    atk: f64,
    duration: f64,
}

pub(super) fn build(data: &Value) -> Box<dyn Rule> {
    let bb = &data["stageSpecial"]["infection"]["bb"];
    let n = |key, fallback| number(&bb[key]).unwrap_or(fallback);
    Box::new(Infection {
        damage: n("damage", 70.),
        aspd: aspd(n("attack_speed", 20.)),
        atk: n("atk", 0.2),
        duration: number(&bb["duration"]).filter(|&v| v > 0.).unwrap_or(300.),
    })
}

impl Rule for Infection {
    fn refresh(&self, actor: &mut Actor, _tile: Option<usize>, _now: f64) {
        if let Some(mut buff) = actor.buffs().iter().find(|b| b.key == KEY).cloned() {
            buff.left = buff.left.max(self.duration);
            actor.put(buff);
            return;
        }
        let mut buff = Buff::new(KEY, json!({"atkPct":self.atk,"aspd":self.aspd}));
        buff.left = self.duration;
        actor.put(buff);
    }

    fn pulse(&self) -> Option<Pulse> {
        Some(Pulse {
            key: KEY,
            damage: self.damage,
            deepsea: false,
        })
    }
}
