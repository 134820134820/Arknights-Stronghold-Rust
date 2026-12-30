use super::helpers::area_allies_in_cross;
use super::*;

const SKILL: &str = "AOEAttack";
const CAST: Cast = Cast::AttackSpeed { clip: 1.833333, max_scale: Some(1.) };
const ON_ATTACK: f64 = 0.7;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("AOEAttack.atk_scale", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, i, _| {
        tick_skill(battle.actor_mut(i), SKILL, 0.);
    }),
    attack_turn: Some(|battle, i, ability, _| {
        let actor = &battle.actors()[i];
        let target = actor.blocker()?;
        if cast_serial(actor, SKILL) > 0 || !can_cast_skill(actor, battle.time(), SKILL) {
            return None;
        }
        let deployment = battle.actors()[target].deployment();
        let scale = *ability.config::<f64>().unwrap();
        let attack = battle.begin_enemy_attack(i, DamageType::Phys);
        let seconds = CAST.seconds(&battle.actors()[i]);
        begin_skill(battle.actor_mut(i), SKILL, 0., seconds);
        on_skill_event(battle, i, SKILL, CAST.at(&battle.actors()[i], ON_ATTACK), move |battle| {
            let struck = &battle.actors()[target];
            if !struck.is_alive() || struck.deployment() != deployment {
                return;
            }
            let others: Vec<_> = area_allies_in_cross(battle, i, struck.tile())
                .filter(|&j| j != target && !battle.actors()[j].is_flying())
                .collect();
            let hit = attack.damage(
                DamageType::Phys, battle.actors()[i].attack() * scale,
                DamagePath::Melee,
                AttackType::Normal,
            );
            battle.deal_damage(target, hit);
            for j in others {
                // A reaction to one splash hit can change the attack before the next.
                let amount = battle.actors()[i].attack() * scale;
                if amount > 0. && battle.actors()[j].is_alive() {
                    let mut hit = attack.effect_damage(
                        DamageType::Phys, amount,
                        DamagePath::Melee,
                        AttackType::Normal,
                    );
                    hit.ignore_select = true;
                    hit.tags.extend(["enemyAbility", "aoeAttack"]);
                    battle.deal_damage(j, hit);
                }
            }
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
