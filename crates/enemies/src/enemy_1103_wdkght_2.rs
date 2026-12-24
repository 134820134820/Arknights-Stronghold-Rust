use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    attack: f64,
    speed: f64,
    cap: usize,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        attack: input.talent_or("enhance.atk", 0.),
        speed: input.talent_or("enhance.attack_speed", 0.),
        cap: input.talent_or("enhance.max_stack_cnt", 1.) as usize,
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    companion_death: Some(|battle, i, victim, ability, reason| {
        if reason != DeathReason::Killed || victim == i { return; }
        let config = ability.config::<Params>().unwrap();
        let knight = &mut battle.actors_mut()[i];
        let key = "reg:boil";
        if let Some(mut buff) = knight.buffs().iter().find(|b| b.key == key).cloned() {
            buff.stacks = (buff.stacks + 1).min(config.cap);
            knight.put(buff);
        } else {
            let mut buff = Buff::new(key, json!({"atkPct": config.attack, "aspd": config.speed}));
            buff.persist = true;
            knight.put(buff);
        }
    }),
    ..Hooks::EMPTY
};
