use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    hits: f64,
    delay: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        hits: input.talent_or("Revive[Trigger].prop_max_hp", 0.),
        delay: input.talent_or("Revive[Trigger].interval", 0.),
    }
}

const REBIRTH: f64 = 1.;
const EMBER: &str = "ab:ember";
const REBORN: &str = "ab:ember:reborn";
const HIT_COUNT: &str = "ab:hitCount";

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(profile),
    prevent_death: Some(prevent_death),
    ..Hooks::EMPTY
};

#[derive(Debug)]
struct Ember {
    original_hp: f64,
    reborn_until: f64,
}

fn ember(actor: &Actor) -> Option<&Ember> {
    actor
        .content()
        .get::<Option<Ember>>()
        .and_then(Option::as_ref)
}

fn profile(actor: &Actor, _: &EnemyAbility) -> EnemyAttackProfile {
    EnemyAttackProfile {
        suppress: ember(actor).is_some(),
        ..EnemyAttackProfile::default()
    }
}

fn prevent_death(battle: &mut Battle, i: usize, ability: &EnemyAbility) -> bool {
    let Some(&Params { hits, delay }) = ability.config::<Params>() else {
        return false;
    };
    let now = battle.time();
    let actor = battle.actor_mut(i);
    if let Some(state) = ember(actor) {
        if now < state.reborn_until {
            actor.set_full();
            return true;
        }
        return false;
    }
    if !(hits > 0. && delay > 0.) {
        return false;
    }
    // Rebirth interrupts the current displacement lock before the cleanse.
    actor.clear_unbalance();
    let original_hp = actor.base_hp();
    battle.cleanse_enemy_rebirth(i);
    let actor = battle.actor_mut(i);
    actor.content_mut().insert(Some(Ember {
        original_hp,
        reborn_until: now + REBIRTH,
    }));
    actor.set_base_hp((hits + 0.5).floor().max(1.));
    actor.set_full();

    let mut hit_count = Buff::new(HIT_COUNT, Value::Null);
    hit_count.flags = json!({"hitCount":true});
    hit_count.persist = true;
    actor.put(hit_count);
    // The enemy lets go of its blocker as it falls. The ember is already unblocked as its invisibility comes on, so it
    // is invisible at once.
    enter_rebirth(battle, i);
    let mut ember = Buff::new(EMBER, Value::Null);
    ember.flags = json!({"disarm":true,"stealth":true});
    ember.persist = true;
    battle.actor_mut(i).put(ember);
    battle.schedule_wave(REBIRTH + delay, Revive(i), false);
    true
}

fn enter_rebirth(battle: &mut Battle, i: usize) {
    let actor = battle.actor_mut(i);
    let mut reborn = Buff::new(REBORN, Value::Null);
    reborn.flags = json!({"invulnerable":true,"untargetable":true,"unblockable":true,"noMove":true,"noDisplace":true});
    reborn.left = REBIRTH;
    actor.put(reborn);

    battle.release(i);
    battle.actor_mut(i).clear_route();
}

#[derive(Debug)]
struct Revive(usize);

impl WaveTimer for Revive {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64> {
        let i = self.0;
        let until = battle.time() + REBIRTH;
        let actor = battle.actor_mut(i);
        if !actor.is_alive() {
            return None;
        }
        // The rebirth restores the original max HP as it begins; normal behaviour resumes only once it ends.
        let state = actor.content_mut().get_mut::<Option<Ember>>()?.as_mut()?;
        state.reborn_until = until;
        let original_hp = state.original_hp;
        actor.remove(HIT_COUNT);
        actor.set_base_hp(original_hp);
        actor.set_full();
        actor.clear_unbalance();
        battle.cleanse_enemy_rebirth(i);
        enter_rebirth(battle, i);

        battle.after_effect(REBIRTH, false, move |battle| {
            let actor = battle.actor_mut(i);
            if actor.is_alive() {
                actor.content_mut().insert(None::<Ember>);
                actor.remove(EMBER);
                actor.remove(REBORN);
                actor.clear_route();
                actor.reset_attack_cooldown();
            }
        });
        None
    }
}
