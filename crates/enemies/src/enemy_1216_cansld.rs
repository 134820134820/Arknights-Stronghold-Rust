use super::enemy_1213_mtrsnp::headshot_mode;
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    ammo: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        ammo: finite_or(&input.record["initSp"], 2.),
        scale: input.talent_or("shotbuff.attack@headshot_atk_scale", 1.),
    }
}

#[derive(Debug)]
struct Shells {
    ammo: f64,
    shot: bool,
}

/// A gunner out of shots goes back to its close attack once nobody blocks it and its last shot is over; blocked, only
/// as its next attack begins.
pub(super) fn put_the_gun_away(actor: &mut Actor, now: f64) {
    if actor.blocker().is_none() && !actor.in_attack_state(now) {
        actor.switch_enemy_mode(0);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(|battle, i, _| {
        let now = battle.time();
        let actor = battle.actor_mut(i);
        if actor.content().get::<Shells>().is_some_and(|shells| shells.ammo <= 0.) {
            put_the_gun_away(actor, now);
        }
    }),
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        let ammo = ability.config::<Params>().unwrap().ammo;
        actor.switch_enemy_mode(headshot_mode(ammo));
        actor.content_mut().insert(Shells {
            ammo,
            shot: false,
        });
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        melee: actor.content().get::<Shells>().unwrap().ammo <= 0.,
        ..Default::default()
    }),
    before_attack: Some(|battle, i, _| {
        let shells = battle.actors_mut()[i]
            .content_mut()
            .get_mut::<Shells>()
            .unwrap();
        shells.shot = shells.ammo > 0.;
    }),
    after_attack: Some(|battle, i, _, _| {
        let actor = battle.actor_mut(i);
        let shells = actor.content_mut().get_mut::<Shells>().unwrap();
        if shells.shot {
            shells.ammo -= 1.;
            let mode = headshot_mode(shells.ammo);
            actor.switch_enemy_mode_before_attack(mode);
        }
    }),
    hit_out: Some(|battle, i, target, ability, damage| {
        if !damage.is_attack || !battle.actors()[i].content().get::<Shells>().unwrap().shot {
            return;
        }
        let scale = ability.config::<Params>().unwrap().scale;
        // Headshots scale the attack before defense or resistance applies.
        damage.amount *= scale;
        let (r, c) = battle.actors()[target].tile();
        let targets = battle
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(j, ally)| {
                let (row, col) = ally.tile();
                (j != target
                    && ally.is_default_ally()
                    && ally.is_alive()
                    && !ally.is_hidden()
                    && !ally.flag(Flag::Untargetable)
                    && !ally.flag(Flag::Sleep)
                    && !ally.flag(Flag::Stealth)
                    && !ally.flag(Flag::Liftoff)
                    && (r - row).abs().max((c - col).abs()) <= 1)
                    .then_some(j)
            })
            .collect::<Vec<_>>();
        for ally in targets {
            let amount = battle.actors()[i].attack() * scale;
            if amount > 0. {
                let mut splash = DamageEvent::new(Some(i), DamageType::Phys, amount);
                splash.is_skill = true;
                splash.can_dodge = false;
                splash.tags.extend(["enemyAbility", "splash"]);
                battle.deal_damage(ally, splash);
            }
        }
    }),
    ..Hooks::EMPTY
};
