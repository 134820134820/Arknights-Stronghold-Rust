use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> i32 {
    // Each hit uses one charge while the remaining count is positive, so a fractional count rounds up.
    input.talent_or("Shield.max_block_damage_cnt", 0.).ceil() as i32
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(&count) = ability.config::<i32>() {
        grant_hit_shield(actor, count);
    }
}

// Granting the shield again refreshes only its hit count.
pub(super) fn grant_hit_shield(actor: &mut Actor, count: i32) {
    if count <= 0 {
        return;
    }
    let mut shield = actor
        .buffs()
        .iter()
        .find(|buff| buff.key == "ab:hitShield")
        .cloned()
        .unwrap_or_else(|| Buff::new("ab:hitShield", Value::Null));
    shield.shield = shield.shield.max(count);
    shield.injury.shield_types = Some(&[DamageType::Phys, DamageType::Arts]);
    actor.put(shield);
}
