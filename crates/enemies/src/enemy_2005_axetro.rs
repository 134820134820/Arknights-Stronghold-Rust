use super::*;

const AXE_STACK: &str = "ab:axeStack";

#[derive(Clone, Debug)]
pub(super) struct Params {
    attack: f64,
    speed: f64,
    cap: usize,
    idle: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        attack: input.talent_or("atkup.atk", 0.),
        speed: input.talent_or("atkup.attack_speed", 0.),
        cap: input.talent_or("atkup.max_stack_cnt", 1.).max(1.) as usize,
        idle: input.talent_or("checker.delay", 4.), // seconds without attacking before it counts as idle
    }
}

/// When the stacks go, unless it fights again first.
#[derive(Debug)]
struct IdleAt(f64);

pub(super) const HOOKS: Hooks = Hooks {
    attached: Some(|battle, source, _, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        let stacks = actor
            .buffs()
            .iter()
            .find(|buff| buff.key == AXE_STACK)
            .map_or(0, |buff| buff.stacks);
        let mut buff = Buff::new(AXE_STACK, json!({"atkPct":p.attack, "aspd":p.speed}));
        buff.stacks = (stacks + 1).min(p.cap);
        buff.persist = true;
        actor.put(buff);
    }),
    tick_hidden: true,
    // Idleness is checked only every 0.5 s.
    tick: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if actor.blocker().is_some() || actor.in_attack_state(now) {
            actor.content_mut().insert(IdleAt(now + p.idle));
        } else if actor.content().get::<IdleAt>().is_some_and(|at| now >= at.0 - 1e-9) {
            actor.remove(AXE_STACK);
        }
    }),
    ..Hooks::EMPTY
};
