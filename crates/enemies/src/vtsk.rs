use super::*;
#[derive(Debug)]
pub(super) struct Params {
    times: u32,
    scale: f64,
    multi: Value,
}
#[derive(Debug, Default)]
struct Multi(u32);
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    let appear = match a.overrides["skills"].as_array() {
        Some(v) => v
            .iter()
            .rev()
            .find(|v| v["prefabKey"] == "Appear")
            .unwrap_or(&Value::Null),
        None => &a.record["appearance"],
    };
    Params {
        times: num(&appear["bb"], "times", 0.).clamp(0., 100.).ceil() as u32,
        scale: a.talent_or("range.attack@atk_scale_range", 1.),
        multi: a.skill("MultiCombat").clone(),
    }
}
fn highest(b: &Battle, targets: impl Iterator<Item = usize>) -> Option<usize> {
    targets.reduce(|a, c| {
        if b.actors()[c].hp() > b.actors()[a].hp() {
            c
        } else {
            a
        }
    })
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        // Entrance strike ("Appear") intentionally fires 0.5 s into the enemy's born entrance animation.
        let n = a.config::<Params>().unwrap().times;
        b.after_effect(0.5, false, move |b| {
            if !b.actors()[i].is_alive() || n == 0 {
                return;
            }
            let Some(lock) = highest(
                b,
                (0..b.actors().len()).filter(|&j| b.enemy_can_target(i, j, true)),
            ) else {
                return;
            };
            for _ in 0..n {
                let (r, c) = b.actors()[lock].tile();
                if let Some(t) = highest(
                    b,
                    (0..b.actors().len()).filter(|&j| {
                        let (y, x) = b.actors()[j].tile();
                        b.enemy_area_selectable(i, j) && (r - y).abs().max((c - x).abs()) <= 1
                    }),
                ) {
                    helpers::hurt(b, Some(i), t, b.actors()[i].attack(), DamageType::Phys);
                }
            }
        });
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = &a.config::<Params>().unwrap().multi;
        if !s.is_null()
            && tick_cooldown(b.actor_mut(i), num(s, "initCooldown", 0.))
            && b.actors()[i].can_cast_enemy_skill(b.time(), false)
        {
            let e = b.actor_mut(i);
            e.content_mut()
                .insert(SkillCooldown(num(s, "cooldown", 0.).max(DT)));
            e.content_mut().insert(Multi(
                num(&s["bb"], "times", 1.).clamp(0., 100.).ceil() as u32
            ));
        }
    }),
    hit_out: Some(|b, i, j, ability, event| {
        if event.is_attack
            && b.actors()[i].blocker() != Some(j)
            && let Some(params) = ability.config::<Params>()
        {
            event.amount *= params.scale;
        }
    }),
    dealt: Some(|b, i, j, _, _, _| {
        let n = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Multi>().0);
        for _ in 1..n {
            if b.actors()[j].is_alive() {
                helpers::hurt(b, Some(i), j, b.actors()[i].attack(), DamageType::Phys);
            }
        }
    }),
    ..Hooks::EMPTY
};
