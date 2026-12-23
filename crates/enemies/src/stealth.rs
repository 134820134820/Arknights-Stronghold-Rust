// Blocking suppresses the enemy's stealth.
use super::*;

pub const STEALTH_BUFF: &str = "ab:stealth";

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    restore: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let restore: f64 = match input.key {
        "enemy_10031_cnvsld"
        | "enemy_10034_cnvsax"
        | "enemy_9008_acbunn"
        | "enemy_2034_sythef"
        | "enemy_2034_sythef_2"
        | "enemy_1389_winbab_2" => 0.0,
        "enemy_1283_sgkill" | "enemy_1283_sgkill_2" => 1.0,
        _ => 3.0,
    };
    Params { restore }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        if let Some(&params) = ability.config() {
            apply(battle.actor_mut(i), params);
        }
    }),
    ..Hooks::EMPTY
};

pub(super) fn apply(actor: &mut Actor, params: Params) {
    let mut b = Buff::new(STEALTH_BUFF, Value::Null);
    b.flags = json!({"stealth":true});
    b.stealth_restore = params.restore;
    b.persist = true;
    actor.put(b);
}
