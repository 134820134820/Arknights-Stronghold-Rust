use super::helpers::child_row;
use super::*;

#[derive(Clone, Debug)]
pub(super) struct BloodAmber {
    count: usize,
    aspd: f64,
    duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> BloodAmber {
    BloodAmber {
        count: input.talent_or("Summon.cnt", 0.).clamp(0., 20.) as usize,
        aspd: input.talent_or("Summon.attack_speed", 0.),
        duration: input.talent_or("Summon.duration", 0.),
    }
}

impl BloodAmber {
    pub(super) fn slow_attacker(&self, battle: &mut Battle, j: Option<usize>) {
        let Some(j) = j else { return };
        let actor = battle.actor_mut(j);
        if self.aspd >= 0.
            || self.duration <= 0.
            || actor.is_enemy()
            || actor.is_device()
            || !actor.is_alive()
            // Only a targetable attacker on the map can
            // be slowed. Sleep and levitation prevent
            // the slow, but camouflage allows it.
            || actor.is_hidden()
            || [Flag::Untargetable, Flag::Invulnerable, Flag::Sleep, Flag::Liftoff]
                .iter()
                .any(|&flag| actor.flag(flag))
            || actor.buffs().iter().any(|buff| buff.key == "reg:spnshd")
        {
            return;
        }
        let mut buff = Buff::new("reg:spnshd", json!({"aspd": self.aspd}));
        buff.left = self.duration;
        actor.put(buff);
    }

    pub(super) fn spawn_children(&self, battle: &mut Battle, i: usize) {
        let (x, y) = battle.actors()[i].position();
        for x in child_row(x, self.count) {
            battle.spawn_stationary_child(i, x, y);
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    taken: Some(|battle, _, ability, injury, _| {
        ability
            .config::<BloodAmber>()
            .unwrap()
            .slow_attacker(battle, injury.source);
    }),
    death: Some(|battle, i, ability, _| {
        ability
            .config::<BloodAmber>()
            .unwrap()
            .spawn_children(battle, i);
    }),
    ..Hooks::EMPTY
};
