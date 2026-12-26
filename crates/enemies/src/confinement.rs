use super::*;

pub const CONFINED_BUFF: &str = "ab:confined";
pub const LIBERTY_BUFF: &str = "ab:liberty";

#[derive(Clone, Copy, Debug)]
pub(super) struct Confinement {
    attacks: f64,
    pub(super) free_all: bool,
    confined_aspd: f64,
    confined_def: f64,
    liberty_atk: f64,
    liberty_def_ignore: f64,
    liberty_res: f64,
    liberty_regen: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Confinement {
    Confinement {
        attacks: input.talent_or("confinement.times", 4.0).round().max(1.0),
        free_all: input.record["freeAll"].as_bool().unwrap_or(false),
        confined_aspd: input.talent_or("confinement.attack_speed", 0.0),
        confined_def: input.talent_or("confinement.def", 0.0),
        liberty_atk: input.talent_or("liberty.atk", 0.0),
        liberty_def_ignore: input.talent_or("liberty.def_penetrate", 0.0),
        liberty_res: input.talent_or("liberty.magic_resistance", 0.0),
        liberty_regen: input.talent_or("liberty.hp_recovery_per_sec", 0.0),
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ConfinementState {
    attacks: f64,
    freed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfinementTurn {
    Unchanged,
    Warning,
    Liberate,
}

impl ConfinementState {
    pub fn before_attack(&mut self, ability: Confinement) -> ConfinementTurn {
        if self.freed {
            return ConfinementTurn::Unchanged;
        }
        self.attacks += 1.0;
        if self.attacks >= ability.attacks {
            ConfinementTurn::Liberate
        } else if self.attacks == ability.attacks - 1.0 {
            ConfinementTurn::Warning
        } else {
            ConfinementTurn::Unchanged
        }
    }

    /// Returns whether the buff replacement must occur, including when another enemy frees this one.
    pub fn liberate(&mut self) -> bool {
        !std::mem::replace(&mut self.freed, true)
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    before_attack: Some(before_attack),
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(&c) = ability.config::<Confinement>() {
        actor.put(Buff::new(CONFINED_BUFF, confined_mods(c)));
    }
}

pub(super) fn confined_mods(c: Confinement) -> Value {
    json!({"aspd": c.confined_aspd, "defFlat": c.confined_def})
}

pub(super) fn liberty_mods(c: Confinement) -> Value {
    json!({"atkPct": c.liberty_atk, "defIgnorePct": c.liberty_def_ignore,
        "resFlat": c.liberty_res, "hpRegen": c.liberty_regen})
}

fn before_attack(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&c) = ability.config::<Confinement>() else {
        return;
    };
    // A palsied prisoner's attack does not count toward its liberty.
    if battle.actors()[i].buffs().iter().any(|b| b.key == "palsy") {
        return;
    }
    if battle.actors_mut()[i]
        .content_mut()
        .get_or_default::<ConfinementState>()
        .before_attack(c)
        != ConfinementTurn::Liberate
    {
        return;
    }
    if c.free_all {
        free_all_prisoners(battle, Some(i));
    } else {
        free_prisoner(battle.actor_mut(i), true);
    }
}

/// Free every prisoner; `by` is the one that frees itself with its own attack.
pub(super) fn free_all_prisoners(battle: &mut Battle, by: Option<usize>) {
    for (i, actor) in battle.actors_mut().iter_mut().enumerate() {
        free_prisoner(actor, by == Some(i));
    }
}

fn free_prisoner(actor: &mut Actor, itself: bool) {
    if !actor.is_alive() {
        return;
    }
    if let Some(ab) = actor
        .enemy_ability()
        .and_then(|a| a.config::<Confinement>())
        .copied()
        && actor
            .content_mut()
            .get_or_default::<ConfinementState>()
            .liberate()
    {
        // The liberator's mode: with the next attack when its own attacks freed it, at once when another enemy did.
        if itself {
            actor.switch_enemy_mode_before_attack(2);
        } else {
            actor.switch_enemy_mode(2);
        }
        actor.remove(CONFINED_BUFF);
        actor.put(Buff::new(LIBERTY_BUFF, liberty_mods(ab)));
    }
}
