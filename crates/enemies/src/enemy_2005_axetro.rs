use super::*;

const AXE_STACK: &str = "ab:axeStack";
const CHECK_PERIOD: f64 = 0.5; // seconds between idle checks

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

#[derive(Debug, Default)]
struct Axe {
    elapsed: f64,
    last: Option<f64>,
}

pub(super) const HOOKS: Hooks = Hooks {
    // Each attack restarts the idle countdown and adds one stack, up to the cap.
    after_attack: Some(|battle, source, ability, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        actor.content_mut().get_or_default::<Axe>().last = Some(now);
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
        let dt = battle.dt();
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        let axe = actor.content_mut().get_or_default::<Axe>();
        axe.elapsed += dt;
        if axe.elapsed >= CHECK_PERIOD - 1e-9 {
            axe.elapsed -= CHECK_PERIOD;
            if axe.last.is_some_and(|last| now - last >= p.idle) {
                axe.last = None;
                actor.remove(AXE_STACK);
            }
        }
    }),
    ..Hooks::EMPTY
};
