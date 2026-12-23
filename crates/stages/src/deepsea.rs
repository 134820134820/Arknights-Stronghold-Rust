// Deep water terrain: damage, attack speed and movement effects.
use super::*;

const KEY: &str = "terrain:deepsea";

struct Deepsea {
    damage: f64,
    aspd: f64,
    movement: f64,
}

pub(super) fn build(data: &Value) -> Box<dyn Rule> {
    let bb = &data["stageSpecial"]["deepsea"]["bb"];
    let bb = if truthy(bb) {
        bb
    } else {
        controller(data, "tideController")
    };
    let n = |key, fallback| number(&bb[key]).unwrap_or(fallback);
    Box::new(Deepsea {
        damage: n("sea_drown[enemy].damage", 40.),
        // Add the attack speed penalty to other percentage bonuses.
        // Multiply final movement speed by the movement factor.
        aspd: n("sea_drown[enemy].attack_speed", -0.6),
        movement: n("sea_drown[enemy].move_speed", 0.6),
    })
}

impl Rule for Deepsea {
    fn accepts(&self, actor: &Actor) -> bool {
        actor.is_enemy()
    }

    fn enter(&self, actor: &mut Actor, _now: f64) {
        actor.put(Buff::stats(
            KEY,
            [(Attr::AspdPct,self.aspd),(Attr::MoveMul,self.movement)],
        ));
    }

    fn leave(&self, actor: &mut Actor) {
        actor.remove(KEY);
    }

    fn pulse(&self) -> Option<Pulse> {
        Some(Pulse {
            key: KEY,
            damage: self.damage,
            deepsea: true,
        })
    }
}
