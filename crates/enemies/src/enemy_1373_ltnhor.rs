use super::skill_sp::ChargedStrike;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    let skill = match input.overrides["skills"].as_array() {
        Some(skills) => skills.iter().rfind(|s| s["prefabKey"] == "attackTwoTarget"),
        None => Some(&input.record["skill"]),
    };
    let sp = skill.map_or(0., |s| num(s, "spCost", 0.));
    if sp > 0. { sp } else { 2. }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_turn: Some(|b, i, a, own_only| {
        if !own_only {
            ChargedStrike::choose(b.actor_mut(i), *a.config::<f64>()?);
        }
        None
    }),
    after_attack: Some(after_attack),
    ..Hooks::EMPTY
};

fn after_attack(battle: &mut Battle, i: usize, ability: &EnemyAbility, targets: &[(usize, u32)]) {
    // the hook now passes every locked target; this kit only ever used the main one
    let target = targets.first().copied();
    if !ChargedStrike::strike(
        battle.actor_mut(i),
        *ability.config::<f64>().unwrap(),
        targets,
    ) {
        return;
    }
    let Some((target, _)) = target else { return };
    let (x, y) = battle.actors()[target].position();
    let source = &battle.actors()[i];
    let pick = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(j, actor)| {
            actor.overlaps_circle(x, y, 1.5) && battle.enemy_area_selectable(i, *j) && *j != target
        })
        .min_by(|(j, a), (k, b)| {
            let (taunt_a, aggro_a) = a.enemy_target_priority();
            let (taunt_b, aggro_b) = b.enemy_target_priority();
            (Some(*j) != source.blocker())
                .cmp(&(Some(*k) != source.blocker()))
                .then_with(|| {
                    taunt_b
                        .partial_cmp(&taunt_a)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| aggro_b.cmp(&aggro_a))
        });
    if let Some((j, _)) = pick {
        helpers::hurt(battle, Some(i), j, source.attack(), DamageType::Phys);
    }
}
