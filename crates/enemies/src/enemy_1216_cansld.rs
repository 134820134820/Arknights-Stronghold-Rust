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
}

/// A gunner out of shots goes back to its close attack once nobody blocks it and its last shot is over; blocked, only
/// as its next attack begins.
pub(super) fn put_the_gun_away(actor: &mut Actor, now: f64) {
    if actor.blocker().is_none() && !actor.in_attack_state(now) {
        actor.switch_enemy_mode(0);
    }
}

/// The 3×3 burst of a shell on tile (r, c), which can be dodged like the shell itself.
fn blast(battle: &mut Battle, shot: Landing, _: DamageType, _: &EnemyAbility) {
    let (x, y) = shot.point;
    let (r, c) = (y.round() as i32, x.round() as i32);
    let targets = battle
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, ally)| {
            let (row, col) = ally.tile();
            (Some(j) != shot.main_target()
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
        helpers::shell_hit(battle, shot, ally, DamageType::Phys, AttackType::Splash);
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
        });
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        melee: actor.content().get::<Shells>().unwrap().ammo <= 0.,
        ..Default::default()
    }),
    prepare_strike: Some(|_, _, ability, _, p| {
        if p.ranged {
            p.attack_scale = ability.config::<Params>().unwrap().scale;
        }
    }),
    after_attack: Some(|battle, i, _, _, _| {
        let actor = battle.actor_mut(i);
        let shells = actor.content_mut().get_mut::<Shells>().unwrap();
        if shells.ammo > 0. {
            shells.ammo -= 1.;
            let mode = headshot_mode(shells.ammo);
            actor.switch_enemy_mode_before_attack(mode);
        }
    }),
    splash: Some(blast),
    ..Hooks::EMPTY
};
