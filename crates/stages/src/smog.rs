use super::*;

const KEY: &str = "terrain:smog";

struct Smog;

pub(super) fn build(_data: &Value) -> Box<dyn Rule> {
    Box::new(Smog)
}

impl Rule for Smog {
    fn accepts(&self, actor: &Actor) -> bool {
        !actor.is_enemy()
    }

    fn enter(&self, actor: &mut Actor, _now: f64) {
        stealth(actor, KEY);
    }

    fn leave(&self, actor: &mut Actor) {
        actor.remove(KEY);
    }
}
