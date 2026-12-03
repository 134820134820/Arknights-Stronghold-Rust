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
        // sktok_tidectrl_* sea_drown[enemy]: ATTACK_SPEED MULTIPLIER (percentage layer) and MOVE_SPEED FINAL_SCALER
        // (0.6 = x0.6).
        aspd: n("sea_drown[enemy].attack_speed", -0.6),
        movement: n("sea_drown[enemy].move_speed", 0.6),
    })
}

impl Rule for Deepsea {
    fn accepts(&self, actor: &Actor) -> bool {
        actor.is_enemy()
    }

    fn enter(&self, actor: &mut Actor, _now: f64) {
        actor.put(Buff::new(
            KEY,
            json!({"aspdPct":self.aspd,"moveMul":self.movement}),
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
