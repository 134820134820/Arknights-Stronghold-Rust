use super::helpers::{area_allies, hurt};
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> Value {
    a.skill("C4").clone()
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = a.config::<Value>().unwrap();
        tick_cooldown(b.actor_mut(i), num(s, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, a, _| {
        let s = a.config::<Value>().unwrap();
        let e = &b.actors()[i];
        if s.is_null()
            || !e.can_cast_enemy_skill(b.time(), false)
            || e.content()
                .get::<SkillCooldown>()
                .map_or(num(s, "initCooldown", 0.), |v| v.0)
                > 1e-9
        {
            return None;
        }
        let ts = b.enemy_skill_targets(
            i,
            num(&s["bb"], "range_radius", e.enemy_definition()?.range_radius),
        );
        if ts.is_empty() {
            return None;
        }
        let e = b.actor_mut(i);
        let n = if e.effective_hp_ratio() < 0.5 { 2 } else { 1 };
        let scale = num(&s["bb"], "atk_scale", 1.);
        e.content_mut()
            .insert(SkillCooldown((num(s, "cooldown", 0.) + 4.8).max(DT)));
        for target in ts.into_iter().take(n) {
            let (x, y) = b.actors()[target].position();
            b.after_effect(1., false, move |b| {
                let area = area_allies(b, i, x, y, 1.).filter(|&j| j != target);
                let area: Vec<_> = area.collect();
                for j in std::iter::once(target).chain(area) {
                    if b.actors()[j].is_alive() {
                        let amount = b.actors()[i].attack() * scale;
                        hurt(b, Some(i), j, amount, DamageType::Phys);
                    }
                }
            });
        }
        Some(4.8)
    }),
    ..Hooks::EMPTY
};
