// Mire stacks once per pulse, twice for sufficiently
// heavy enemies, up to the stack cap. Each stack reduces
// attack speed for every unit and movement speed for
// enemies. Both penalties add to other percentage modifiers.
use super::*;

const KEY: &str = "terrain:mire";

struct Mire {
    interval: f64,
    aspd: f64,
    movement: f64,
    max: f64,
    heavy_weight: f64,
}

#[derive(Debug, Default)]
struct MireState {
    entered_at: f64,
    triggers: f64,
    stacks: f64,
}

pub(super) fn build(data: &Value) -> Box<dyn Rule> {
    let mire = &data["stageSpecial"]["mire"];
    let device = controller(data, "mireController");
    let m = |k, dk, fallback| {
        let v = &mire[k];
        number(if v.is_null() { &device[dk] } else { v }).unwrap_or(fallback)
    };
    Box::new(Mire {
        interval: number(&mire["intervalSec"])
            .filter(|&v| v > 0.)
            .unwrap_or(1.),
        // ATTACK_SPEED MULTIPLIER: the attack-speed percentage layer, not attack-speed points.
        aspd: m("aspdPerStack", "attack_speed", -0.05),
        movement: m("moveMulPerStack", "move_speed", -0.05),
        max: m("maxStacks", "max_stack_cnt", 10.).floor().max(1.),
        heavy_weight: m("heavyWeight", "value", 3.),
    })
}

impl Rule for Mire {
    fn enter(&self, actor: &mut Actor, now: f64) {
        actor.content_mut().insert(MireState {
            entered_at: now,
            ..Default::default()
        });
    }

    fn leave(&self, actor: &mut Actor) {
        actor.remove(KEY);
        self.reset(actor);
    }

    fn reset(&self, actor: &mut Actor) {
        if let Some(state) = actor.content_mut().get_mut::<MireState>() {
            *state = MireState::default();
        }
    }

    fn refresh(&self, actor: &mut Actor, _tile: Option<usize>, now: f64) -> f64 {
        let enemy = actor.is_enemy();
        let heavy = enemy && actor.mass() >= self.heavy_weight;
        let state = actor.content_mut().get_or_default::<MireState>();
        let due = 1. + ((now - state.entered_at + 1e-9) / self.interval).floor();
        let next = state.entered_at + due.max(state.triggers) * self.interval;
        if due <= state.triggers {
            return next;
        }
        let weight = if heavy { 2. } else { 1. };
        let stacks = (state.stacks + weight * (due - state.triggers)).min(self.max);
        state.triggers = due;
        if stacks == state.stacks {
            return next;
        }
        state.stacks = stacks;
        let aspd = self.aspd * stacks;
        let speed=(Attr::AspdPct,aspd);
        actor.put(if enemy {
            Buff::stats(KEY, [speed,(Attr::MovePct,self.movement * stacks)])
        } else {
            Buff::stats(KEY, [speed])
        });
        next
    }
}
