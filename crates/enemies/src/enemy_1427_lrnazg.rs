use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    num(input.record, "radius", 1.3)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(super::enemy_1422_lrsldr::follow_the_ground),
    lock_targets: Some(|battle, enemy, ability, targets| {
        let radius = *ability.config::<f64>().unwrap();
        let (x, y) = battle.actors()[enemy].position();
        let infected = battle.terrain_at_actor(enemy) == Some("infection");
        let mut expanded: Vec<_> = (0..battle.actors().len())
            .filter(|&i| {
                let a = &battle.actors()[i];
                !a.is_device()
                    && battle.enemy_can_target(enemy, i, true)
                    && (a.overlaps_circle(x, y, radius)
                        || (infected && battle.terrain_at_actor(i) == Some("infection")))
            })
            .collect();
        if !expanded.is_empty() {
            battle.sort_enemy_attack_targets(enemy, &mut expanded);
            *targets = expanded;
        }
    }),
    ..Hooks::EMPTY
};
