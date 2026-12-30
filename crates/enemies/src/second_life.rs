use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    hits: f64,
    delay: f64,
    shields: i32,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        hits: input.talent_or("Revive[Trigger].prop_max_hp", 0.),
        delay: input.talent_or("Revive[Trigger].interval", 0.),
        shields: input.talent_or("Aura.max_damage_block_cnt", 0.) as i32,
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(profile),
    prevent_death: Some(prevent_death),
    ..Hooks::EMPTY
};

fn profile(actor: &Actor, _: &EnemyAbility) -> EnemyAttackProfile {
    EnemyAttackProfile {
        suppress: recovering(actor),
        ..EnemyAttackProfile::default()
    }
}

#[derive(Debug, Default)]
struct Revival(Option<f64>);

fn recovering(a: &Actor) -> bool {
    a.content().get::<Revival>().and_then(|r| r.0).is_some()
}

fn prevent_death(battle: &mut Battle, i: usize, ability: &EnemyAbility) -> bool {
    let Some(&Params { hits, delay, shields }) = ability.config::<Params>() else {
        return false;
    };
    let now = battle.time();
    let a = &mut battle.actors_mut()[i];
    if let Some(until) = a.content().get::<Revival>().and_then(|r| r.0) {
        if now < until {
            a.set_full();
        }
        return now < until;
    }
    if hits <= 0. || delay <= 0. {
        return false;
    }
    reborn(battle, i, hits.round().max(1.));
    let a = battle.actor_mut(i);
    for (key, flags) in [
        ("ab:hitCount", json!({"hitCount":true,"noHeal":true,"healFree":true})),
        ("ab:regen", json!({"disarm":true,"unblockable":true})),
    ] {
        let mut b = Buff::new(key, Value::Null);
        b.flags = flags;
        b.persist = true;
        a.put(b);
    }
    battle.after_effect(REBIRTH, false, move |b| share_shields(b, i, shields));
    battle.after_effect(REBIRTH + delay, false, move |b| come_back(b, i));
    true
}

fn reborn(battle: &mut Battle, i: usize, hp: f64) {
    let until = battle.time() + REBIRTH;
    battle.actor_mut(i).clear_unbalance();
    battle.cleanse_enemy_rebirth(i);
    let a = battle.actor_mut(i);
    a.content_mut().insert(Revival(Some(until)));
    a.set_base_hp(hp);
    a.set_full();
    enter_rebirth(battle, i);
}

fn share_shields(battle: &mut Battle, i: usize, shields: i32) {
    let a = &battle.actors()[i];
    if !a.is_alive() || shields <= 0 {
        return;
    }
    let (x, y) = a.position();
    for (j, b) in battle.actors_mut().iter_mut().enumerate() {
        if j != i
            && b.enemy_definition().is_some()
            && b.is_alive()
            && !b.is_hidden()
            && b.centre_in_circle(x, y, 1.8)
        {
            super::lysdb::grant_hit_shield(b, shields);
        }
    }
}

fn come_back(battle: &mut Battle, i: usize) {
    let a = battle.actor_mut(i);
    if !a.is_alive() {
        return;
    }
    let hp = a.enemy_definition().unwrap().max_hp;
    a.remove("ab:hitCount");
    reborn(battle, i, hp);
    battle.after_effect(REBIRTH, false, move |battle| {
        let a = battle.actor_mut(i);
        if a.is_alive() {
            a.content_mut().insert(Revival(None));
            a.remove("ab:regen");
            a.remove(REBORN);
            a.clear_route();
            a.reset_attack_cooldown();
        }
    });
}
