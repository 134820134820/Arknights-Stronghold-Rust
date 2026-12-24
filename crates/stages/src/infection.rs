// Infection terrain: damage, attack speed and ATK effects.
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
    fn refresh(&self, actor: &mut Actor, _tile: Option<usize>, _now: f64) -> f64 {
        if !self.sustain(actor) {
            let mut buff = Buff::stats(KEY, [(Attr::AtkPct,self.atk),(Attr::Aspd,self.aspd)]);
            buff.left = self.duration;
            actor.put(buff);
        }
        ON_CHANGE
    }

    fn sustain(&self, actor: &mut Actor) -> bool {
        actor.reapply_terrain(KEY, self.duration)
    }

    fn pulse(&self) -> Option<Pulse> {
        Some(Pulse {
            key: KEY,
            damage: self.damage,
            deepsea: false,
        })
    }
}
