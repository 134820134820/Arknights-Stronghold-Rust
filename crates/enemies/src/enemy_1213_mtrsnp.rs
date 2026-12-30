use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    ammo: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        ammo: finite_or(&input.record["initSp"], 1.),
        scale: input.talent_or("shotbuff.attack@headshot_atk_scale", 2.),
    }
}

#[derive(Debug)]
struct Headshot {
    ammo: f64,
    shot: bool,
}

/// An attack begun with SP left is a head shot, any other one an ordinary attack.
pub(super) fn headshot_mode(ammo: f64) -> usize {
    usize::from(ammo > 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        let ammo = ability.config::<Params>().unwrap().ammo;
        actor.switch_enemy_mode(headshot_mode(ammo));
        actor.content_mut().insert(Headshot {
            ammo,
            shot: false,
        });
    }),
    before_attack: Some(|battle, i, _| {
        let shot = battle.actors_mut()[i]
            .content_mut()
            .get_mut::<Headshot>()
            .unwrap();
        shot.shot = shot.ammo > 0.;
    }),
    after_attack: Some(|battle, i, _, target, _| {
        let actor = battle.actor_mut(i);
        let shot = actor.content_mut().get_mut::<Headshot>().unwrap();
        if shot.shot && !target.is_empty() {
            shot.ammo -= 1.;
            let mode = headshot_mode(shot.ammo);
            actor.switch_enemy_mode_before_attack(mode);
        }
    }),
    hit_out: Some(|battle, i, _, ability, damage| {
        if damage.is_attack() && battle.actors()[i].content().get::<Headshot>().unwrap().shot {
            // Headshots scale the attack before defense or resistance applies.
            damage.amount *= ability.config::<Params>().unwrap().scale;
        }
    }),
    ..Hooks::EMPTY
};
