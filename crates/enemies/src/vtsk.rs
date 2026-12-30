// An entry barrage, then a charged multi-hit melee attack.
use super::*;
/// Clip that sets the length of the entry cast. Attack speed can shorten it but never stretch it.
const APPEAR_CLIP: f64 = 181. / 30.;
/// The barrage reaches its spot after 0.8 s, then strikes every 0.5333 s, the first time one interval
/// after arriving.
const APPEAR_REACH: f64 = 0.8;
const APPEAR_INTERVAL: f64 = 0.5333;

#[derive(Clone, Debug)]
pub(super) struct Params {
    appear: Value,
    times: u32,
    scale: f64,
    multi: family::EnemySkill,
}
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
        appear: appear.clone(),
        times: num(&appear["bb"], "times", 0.).clamp(0., 100.).ceil() as u32,
        scale: a.talent_or("range.attack@atk_scale_range", 1.),
        multi: a.enemy_skill("MultiCombat"),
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
/// The entrance barrage, cast once on the first frame the main attack is ready after spawning; silence
/// does not stop it. It flies at once at the unit with the most HP on the field, stays on the spot it
/// reaches, and each strike hits the unit with the most HP in the 3×3 around it, up to `times` strikes.
/// The strikes go on after the cast is interrupted or the vtsk dies.
fn appear(b: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let e = &b.actors()[i];
    if p.appear.is_null() || !skill_ready(e, "Appear") || !can_cast_skill(e, b.time(), "Appear") {
        return None;
    }
    let lock = highest(b, (0..b.actors().len()).filter(|&j| b.enemy_can_target(i, j, true)));
    let cast = Cast::AttackSpeed { clip: APPEAR_CLIP, max_scale: Some(1.) };
    let e = b.actor_mut(i);
    let seconds = cast.seconds(e);
    begin_skill(e, "Appear", f64::INFINITY, seconds);
    if let Some(lock) = lock {
        let (r, c) = b.actors()[lock].tile();
        for k in 1..=p.times {
            b.after_effect(APPEAR_REACH + APPEAR_INTERVAL * f64::from(k), false, move |b| {
                let target = highest(
                    b,
                    (0..b.actors().len()).filter(|&j| {
                        let (y, x) = b.actors()[j].tile();
                        b.enemy_area_selectable(i, j) && (r - y).abs().max((c - x).abs()) <= 1
                    }),
                );
                if let Some(t) = target {
                    helpers::projectile_hit(b, i, t, b.actors()[i].attack(), DamageType::Phys);
                }
            });
        }
    }
    Some(seconds)
}

/// While blocked, this skill replaces the melee attack on the frame that attack is ready. It hits only
/// the blocker, never from range: first 3.033 s into a 4.966667 s clip, then `times` - 1 more hits 0.1
/// s apart. Attack speed can shorten the clip and its hit times but never stretch them.
fn multi_combat(b: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let s = &p.multi.record;
    let e = &b.actors()[i];
    if s.is_null()
        || !skill_turn::ready(e, "MultiCombat", num(s, "initCooldown", 0.))
        || !p.multi.pickable(e)
        || !can_cast_skill(e, b.time(), "MultiCombat")
    {
        return None;
    }
    let target = e.blocker()?;
    let cast = Cast::AttackSpeed { clip: 149. / 30., max_scale: Some(1.) };
    let e = b.actor_mut(i);
    let seconds = cast.seconds(e);
    begin_skill(e, "MultiCombat", num(s, "cooldown", 0.), seconds);
    let times = num(&s["bb"], "times", 1.).clamp(1., 100.).ceil() as u32;
    for k in 0..times {
        let at = cast.at(&b.actors()[i], 91. / 30. + 0.1 * f64::from(k));
        on_skill_event(b, i, "MultiCombat", at, move |b| {
            if b.actors()[target].is_alive() {
                helpers::hurt(
                    b, Some(i), target, b.actors()[i].attack(), DamageType::Phys,
                    DamagePath::Melee,
                    AttackType::Normal,
                );
            }
        });
    }
    Some(seconds)
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_turn: Some(|b, i, a, _| {
        let p = a.config::<Params>().unwrap();
        appear(b, i, p).or_else(|| multi_combat(b, i, p))
    }),
    tick_hidden: true,
    // The timers only; the casts are picked in the attack turn.
    tick: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        if !p.appear.is_null() {
            tick_skill(b.actor_mut(i), "Appear", num(&p.appear, "initCooldown", 0.));
        }
        let s = &p.multi.record;
        if !s.is_null() {
            tick_skill(b.actor_mut(i), "MultiCombat", num(s, "initCooldown", 0.));
        }
    }),
    hit_out: Some(|b, i, j, ability, event| {
        if event.is_attack()
            && b.actors()[i].blocker() != Some(j)
            && let Some(params) = ability.config::<Params>()
        {
            event.amount *= params.scale;
        }
    }),
    ..Hooks::EMPTY
};
