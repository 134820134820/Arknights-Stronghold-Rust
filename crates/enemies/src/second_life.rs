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
    let Some(&Params { hits, delay, .. }) = ability.config::<Params>() else {
        return false;
    };
    let now = battle.time();
    let a = &mut battle.actors_mut()[i];
    if let Some(due) = a.content().get::<Revival>().and_then(|r| r.0) {
        if now < due - delay {
            a.set_full();
            return true;
        }
        return false;
    }
    if hits <= 0. || delay <= 0. {
        return false;
    }
    a.content_mut().insert(Revival(Some(now + 1. + delay)));
    a.clear_unbalance();
    battle.cleanse_enemy_rebirth(i);
    let a = battle.actor_mut(i);
    a.set_base_hp(hits.round().max(1.));
    a.set_full();
    for (key, flags, time, persist) in [
        ("ab:hitCount", json!({"hitCount":true}), f64::INFINITY, true),
        (
            "ab:regen",
            json!({"disarm":true,"unblockable":true}),
            f64::INFINITY,
            true,
        ),
        (
            "ab:regen:reborn",
            json!({"invulnerable":true,"untargetable":true,"unblockable":true,"noMove":true,"noDisplace":true}),
            1.,
            false,
        ),
    ] {
        let mut b = Buff::new(key, Value::Null);
        b.flags = flags;
        b.left = time;
        b.persist = persist;
        a.put(b);
    }
    a.clear_route();
    battle.release(i);
    battle.schedule_wave(
        1.,
        Recovery {
            actor: i,
            revive: false,
        },
        false,
    );
    battle.schedule_wave(
        1. + delay,
        Recovery {
            actor: i,
            revive: true,
        },
        false,
    );
    true
}

fn timer(battle: &mut Battle, i: usize, revive: bool) {
    let a = &mut battle.actors_mut()[i];
    if !a.is_alive() || !recovering(a) {
        return;
    }
    let Some(shields) = a
        .enemy_ability()
        .and_then(|a| a.config::<Params>())
        .map(|p| p.shields)
    else {
        return;
    };
    if revive {
        a.content_mut().insert(Revival(None));
        a.set_base_hp(a.enemy_definition().unwrap().max_hp);
        for key in ["ab:hitCount", "ab:regen", "ab:regen:reborn"] {
            a.remove(key);
        }
        a.set_full();
        a.clear_route();
        a.reset_attack_cooldown();
    } else {
        let (x, y) = a.position();
        for (j, b) in battle.actors_mut().iter_mut().enumerate() {
            if j != i
                && b.enemy_definition().is_some()
                && b.is_alive()
                && !b.is_hidden()
                && b.body_near(x, y, 1.8)
                && shields > 0
            {
                super::lysdb::grant_hit_shield(b, shields);
            }
        }
    }
}

#[derive(Debug)]
struct Recovery {
    actor: usize,
    revive: bool,
}

impl WaveTimer for Recovery {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64> {
        timer(battle, self.actor, self.revive);
        None
    }
}
