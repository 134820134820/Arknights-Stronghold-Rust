// On entering a Leithanian speed tile, an allied
// operator or summon gains flat attack speed.
// An enemy instead gains a movement-speed multiplier.
// The season's tiles grant 25 attack speed or multiply
// movement speed by 1.5. Allied devices receive
// neither bonus. Leaving the tile preserves the bonus.
// Entering another speed tile replaces the existing
// bonus of the same kind, so repeated visits never stack.
use super::*;

const ATTACK_SPEED: &str = "tile_speed_up[atk-spd]";
const MOVE_SPEED: &str = "tile_speed_up[move-spd]";
/// Operators and summons qualify for attack speed. Allied devices do not.
const PROFESSIONS: &[&str] = &[
    "WARRIOR", "SNIPER", "TANK", "MEDIC", "SUPPORT", "CASTER", "SPECIAL", "TOKEN", "PIONEER",
];

struct Speedup {
    aspd: f64,
    movement: f64,
}

pub(super) fn build(data: &Value) -> Box<dyn Rule> {
    let bb = &data["stageSpecial"]["speedup"];
    Box::new(Speedup {
        aspd: aspd(number(&bb["attack_speed"]).unwrap_or(25.)),
        movement: number(&bb["move_speed"]).unwrap_or(1.5),
    })
}

impl Rule for Speedup {
    fn enter(&self, actor: &mut Actor, _now: f64) {
        if actor.is_enemy() {
            actor.put(Buff::stats(MOVE_SPEED, [(Attr::MoveMul, self.movement)]));
        } else if actor.profession().is_some_and(|p| PROFESSIONS.contains(&p)) {
            actor.put(Buff::stats(ATTACK_SPEED, [(Attr::Aspd, self.aspd)]));
        }
    }
}

