use super::helpers::area_allies;
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    children: usize,
    aspd: f64,
    duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        children: input.talent_or("DeadSpawn.cnt", 0.).clamp(0., 20.) as usize,
        aspd: input.talent_or("DeadBoom.attack_speed", 0.),
        duration: input.talent_or("DeadBoom.duration", 0.),
    }
}

fn splash_targets(battle: &Battle, i: impl Into<Option<usize>>, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
    area_allies(battle, i, x, y, radius)
        .filter(|&j| !battle.actors()[j].is_flying())
        .collect()
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    splash: Some(|b, shot, kind, _| {
        for j in splash_targets(b, shot.source(b), shot.point, 1.) {
            if Some(j) != shot.main_target() {
                helpers::shell_hit(b, shot, j, kind, AttackType::Normal);
            }
        }
    }),
    death: Some(|battle, i, ability, _| {
        let p = ability.config::<Params>().unwrap();
        // Each child spawns within half a tile on each axis after its own delay of up to 0.7 s.
        super::split::scatter(battle, i, p.children);
        let actor = &battle.actors()[i];
        if actor.flag(Flag::Silence) {
            return;
        }
        let amount = actor.attack();
        let key = format!("ab:teaBoom:{}", i + 1);
        for j in splash_targets(battle, i, battle.actors()[i].position(), 1.25) {
            let mut hit = DamageEvent::classified(
                None, DamageType::Arts, amount,
                DamagePath::NotApplicable,
                AttackType::Splash,
            );
            hit.is_skill = true;
            hit.tags = vec!["enemyAbility", "teaBoom"];
            battle.deal_damage(j, hit);
            if p.duration > 0. && p.aspd != 0. && battle.actors()[j].is_alive() {
                let mut buff = Buff::new(&key, json!({"aspd": p.aspd}));
                // Status resistance shortens the attack speed reduction.
                buff.resistible = true;
                buff.left = p.duration;
                battle.actor_mut(j).put(buff);
            }
        }
    }),
    ..Hooks::EMPTY
};
