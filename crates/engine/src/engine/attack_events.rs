use super::*;

/// The effective profile of one strike, passed to the before-attack listeners. Targets were already
/// acquired with priority and max_targets; listeners may use those fields to select replacement
/// targets.
#[derive(Clone, Copy, Debug)]
pub struct StrikeProfile {
    pub damage: DamageType,
    pub attack_scale: f64,
    pub heal_scale: f64,
    pub element_heal_ratio: f64,
    pub hits: usize,
    pub splash_radius: f64,
    pub ranged: bool,
    pub projectile: Projectile,
    pub priority: Option<TargetPriority>,
    pub max_targets: usize,
    /// Enemy content can own the damage itself in its post-attack handler.
    pub defer_hit: bool,
    pub preserve_ammo: bool,
    /// A multi-shot attack that selects a fresh single target before each shot.
    pub spell_targets: bool,
    /// Extra arts splash scale selected before launch and carried to each impact.
    pub bonus_arts_scale: f64,
}

pub(in crate::engine) fn install(h: &mut Hooks) {
    h.on_before_attack
        .on(50, false, |b, i, targets, _, profile| {
            if let Some(ability) = b.actors[i].enemy_ability().cloned() {
                (b.registry.waves.before_attack)(b, i, &ability, targets, profile);
            }
        });
    h.on_attack.on(50, false, |b, i, _, _, deployments| {
        if let Some((cast, targets)) = deployments
            && let Some(ability) = b.actors[i].enemy_ability().cloned()
        {
            (b.registry.waves.after_attack)(b, i, &ability, targets, cast);
        }
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, p| {
        b.on_before_attack_launch(i, targets, p.splash_radius);
        if b.actors[i].op.is_none() {
            return;
        }
        b.unit_append_friendly_targets(i, targets);
        b.unit_attack_crit_buff(i);
    });
    h.on_attack.on(0, false, |b, i, _, skill, _| {
        if let Some(heal) = b.actors[i]
            .skill_definition()
            .filter(|_| skill && b.actors[i].active)
            .and_then(|s| s.attack.self_heal_barrier.as_ref())
        {
            b.heal_with_options(i, i, b.actors[i].s.hp * heal.heal_ratio, HealOptions::SELF);
        }

        if b.actors[i].op.is_some() {
            b.unit_clear_attack_crit_buff(i);
            b.apply_attack_shield(i);
        }
    });
}
