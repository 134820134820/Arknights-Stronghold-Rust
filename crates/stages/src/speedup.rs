// 莱塔尼亚加速地块 tile_speedup. Template tile_speedup, ON_BUFF_LATE_ENABLE (the tile buff becoming active on a unit):
// - IfTarget CHARACTER + IfTargetSide ALLY + CheckTargetProfession [WARRIOR, SNIPER, TANK, MEDIC, SUPPORT, CASTER,
//   SPECIAL, TOKEN, PIONEER] -> CreateBuff tile_speed_up[atk-spd]: ATTACK_SPEED ADDITION, blackboard attack_speed;
// - otherwise IfTarget ENEMY + IfTargetSide ENEMY -> CreateBuff tile_speed_up[move-spd]: MOVE_SPEED FINAL_SCALER,
//   blackboard move_speed.
// Both created buffs are templateKey "empty", not derived (_isDerivedBuff false), lifeTimeType INFINITY, maxStackCnt 1,
// overrideType DEFAULT: they outlive the tile buff, so leaving the tile keeps them, and entering again replaces the
// same key instead of stacking. Level tiles carry attack_speed 25 and move_speed 1.5 (level_act3autochess_m12).
use super::*;

const ATTACK_SPEED: &str = "tile_speed_up[atk-spd]";
const MOVE_SPEED: &str = "tile_speed_up[move-spd]";
/// CheckTargetProfession list of the success branch. TRAP is absent, so our devices get nothing.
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
            actor.put(Buff::new(MOVE_SPEED, json!({"moveMul": self.movement})));
        } else if actor.profession().is_some_and(|p| PROFESSIONS.contains(&p)) {
            actor.put(Buff::new(ATTACK_SPEED, json!({"aspd": self.aspd})));
        }
    }
}
