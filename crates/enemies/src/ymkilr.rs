use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = match input.overrides["skills"].as_array() {
        Some(skills) => skills
            .iter()
            .rev()
            .find(|skill| skill["prefabKey"] == "InvisibleCombat")
            .unwrap_or(&Value::Null),
        None => &input.record["skill"],
    };
    let scale = finite_or(&skill["bb"]["atk_scale"], 1.);
    Params {
        scale: if scale == 0. { 1. } else { scale },
    }
}

#[derive(Debug)]
struct ShadowMark {
    armed: bool,
    was_stealthed: bool,
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    before_tick: Some(tick),
    hit_out: Some(|battle, i, _, ability, event| {
        if event.is_attack && event.path == Some(AttackPath::Melee) {
            event.amount *= marked_scale(&battle.actors()[i], ability);
        }
    }),
    after_attack: Some(after_attack),
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, _: &EnemyAbility) {
    let mut buff = Buff::new(stealth::STEALTH_BUFF, Value::Null);
    buff.flags = json!({"stealth":true});
    buff.persist = true;
    actor.put(buff);
    actor.content_mut().insert(ShadowMark {
        armed: true,
        was_stealthed: true,
    });
}

fn tick(actor: &mut Actor, _: &EnemyAbility) {
    let stealthed = actor.stealthed();
    if let Some(mark) = actor.content_mut().get_mut::<ShadowMark>() {
        mark.armed |= stealthed && !mark.was_stealthed;
        mark.was_stealthed = stealthed;
    }
}

fn marked_scale(actor: &Actor, ability: &EnemyAbility) -> f64 {
    ability
        .config::<Params>()
        .filter(|_| {
            actor
                .content()
                .get::<ShadowMark>()
                .is_some_and(|mark| mark.armed)
        })
        .map_or(1., |params| params.scale)
}

fn after_attack(battle: &mut Battle, i: usize, _: &EnemyAbility, _: &[(usize, u32)]) {
    if let Some(mark) = battle.actors_mut()[i].content_mut().get_mut::<ShadowMark>() {
        mark.armed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_stealth_reentry_rearms_a_spent_strike() {
        let mut actor = Actor::new("enemy_1299_ymkilr".into(), (0, 0), Default::default());
        let ability = EnemyAbility::new(0, Params { scale: 2. });
        spawn(&mut actor, &ability);
        assert_eq!(marked_scale(&actor, &ability), 2.);
        actor.content_mut().get_mut::<ShadowMark>().unwrap().armed = false;
        tick(&mut actor, &ability);
        assert_eq!(marked_scale(&actor, &ability), 1.);
        let mut reveal = Buff::new("reveal", Value::Null);
        reveal.flags = json!({"reveal":true});
        actor.put(reveal);
        tick(&mut actor, &ability);
        assert_eq!(marked_scale(&actor, &ability), 1.);
        actor.remove("reveal");
        tick(&mut actor, &ability);
        assert_eq!(marked_scale(&actor, &ability), 2.);
    }
}
