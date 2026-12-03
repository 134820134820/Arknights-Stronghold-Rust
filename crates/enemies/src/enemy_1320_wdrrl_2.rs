use super::*;

#[derive(Debug, Default)]
struct Spent(bool);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("AOEAttack.atk_scale", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    hit_out: Some(|battle, i, _, ability, event| {
        let actor = &battle.actors()[i];
        if event.is_attack
            && event.path == Some(AttackPath::Melee)
            && !actor.content().get::<Spent>().is_some_and(|state| state.0)
            && let Some(scale) = ability.config::<f64>()
            && *scale > 0.
        {
            event.amount *= scale;
        }
    }),
    dealt: Some(|battle, enemy, target, ability, _, _| {
        if std::mem::replace(
            &mut battle
                .actor_mut(enemy)
                .content_mut()
                .get_or_default::<Spent>()
                .0,
            true,
        ) {
            return;
        }
        let (x, y) = battle.actors()[target].position();
        let scale = *ability.config::<f64>().unwrap();
        let targets: Vec<_> = (0..battle.actors().len())
            .filter(|&j| {
                let a = &battle.actors()[j];
                j != target
                    && !a.is_enemy()
                    && a.is_alive()
                    && !a.is_hidden()
                    && !a.is_device()
                    && a.body_near(x, y, 1.)
            })
            .collect();
        for j in targets {
            // A reaction to one splash hit can change the attack before the next.
            let amount = battle.actors()[enemy].attack() * scale;
            if amount > 0. && battle.actors()[j].is_alive() {
                let mut hit = DamageEvent::new(Some(enemy), DamageType::Phys, amount);
                hit.is_skill = true;
                hit.can_dodge = false;
                hit.ignore_select = true;
                hit.tags.extend(["enemyAbility", "aoeAttack"]);
                battle.deal_damage(j, hit);
            }
        }
    }),
    after_attack: Some(|battle, enemy, _, _| {
        battle.actor_mut(enemy).content_mut().insert(Spent(true));
    }),
    ..Hooks::EMPTY
};
