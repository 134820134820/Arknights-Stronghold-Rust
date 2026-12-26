use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    res: f64,
    hp: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        res: input.talent_or("Refracting.magic_resistance", 0.),
        hp: input.talent_or("Refracting.max_hp", 0.),
    }
}

#[derive(Debug, Default)]
struct Mirror {
    enabled: Option<bool>,
    lost_hp_bonus: bool,
}

pub(super) const HOOKS: Hooks = Hooks {
    before_tick: Some(|actor, ability| {
        let config = ability.config::<Params>().unwrap();
        let silent = actor.flag(Flag::Silence);
        let mirror = actor.content_mut().get_or_default::<Mirror>();
        mirror.lost_hp_bonus |= silent;
        let mode = usize::from(mirror.lost_hp_bonus);
        if let Some(enabled) = refraction::refraction_changed(&mut mirror.enabled, silent) {
            if enabled {
                let mods = if config.hp != 0. && !mirror.lost_hp_bonus {
                    json!({"resFlat": config.res, "hpPct": config.hp})
                } else {
                    json!({"resFlat": config.res})
                };
                let mut buff = Buff::new(refraction::REFRACTION_BUFF, mods);
                buff.persist = true;
                actor.put(buff);
            } else {
                actor.remove(refraction::REFRACTION_BUFF);
            }
        }
        actor.switch_enemy_mode(mode); // the first silence, for good
    }),
    ..Hooks::EMPTY
};
