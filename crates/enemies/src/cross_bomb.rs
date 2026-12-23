use super::helpers::{cross_direction, cross_target};
use super::*;
/// When each shell leaves, in seconds of the clip: 1.867, 2.033 and 2.233.
const ON_ATTACK: [f64; 3] = [56. / 30., 61. / 30., 67. / 30.];
pub(super) fn read(a: AbilityInput<'_>) -> (family::EnemySkill, f64) {
    // the shell count and scale the cast reads from the CrossBomb blackboard
    if !a.skill("CrossBomb").is_null() {
        a.skill_need("CrossBomb", "times");
        a.skill_need("CrossBomb", "atk_scale");
    }
    (
        a.enemy_skill("CrossBomb"),
        (1. - a.talent_or("DmgResist.damage_resistance", 0.4)).max(0.),
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    incoming: Some(|b, i, a, d| {
        if b.actors()[i].blocker().is_none()
            && matches!(d.kind, DamageType::Phys | DamageType::Arts)
        {
            d.multiplier *= a.config::<(family::EnemySkill, f64)>().unwrap().1;
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = &a.config::<(family::EnemySkill, f64)>().unwrap().0.record;
        if !s.is_null() {
            tick_skill(b.actor_mut(i), "CrossBomb", num(s, "initCooldown", 0.));
        }
    }),
    attack_turn: Some(|b, i, a, _| {
        let skill = &a.config::<(family::EnemySkill, f64)>().unwrap().0;
        let s = &skill.record;
        let e = &b.actors()[i];
        // CrossBomb is of the ATTACK family only: a blocked guard fights its blocker with its melee Combat.
        if s.is_null()
            || !skill_turn::ready(e, "CrossBomb", num(s, "initCooldown", 0.))
            || !skill.pickable(e)
            || !can_cast_skill(e, b.time(), "CrossBomb")
        {
            return None;
        }
        // CrossBomb picks its own target, by the same rule as 直击.
        let j = cross_target(b, i)?;
        let (dx, dy) = cross_direction(b, i, j);
        let dir = (f64::from(dx), f64::from(dy));
        let p = &s["bb"];
        let scale = num(p, "atk_scale", 0.5);
        // Each shell flies along the aimed line (speed 5,
        // lifetime 10 s, 0.3 hit radius) and explodes on the
        // first ally it meets (blast radius 1, atk_scale x
        // ATK physical). Assumes ATK is sampled at shot time.
        let shot = move |b: &mut Battle| {
            let amount = b.actors()[i].attack() * scale;
            b.enemy_line_projectile(i, dir, 5., 10., 0.3, move |b, _, x, y| {
                // The shell stops on the first non-decoy
                // within 0.3 tiles. Its blast hits all
                // eligible allies within one tile of impact.
                for j in super::helpers::projectile_blast(b, x, y, 1.) {
                    super::helpers::projectile_hit(b, i, j, amount, DamageType::Phys);
                }
                true
            });
        };
        // The 3.033333 s clip speeds up with attack speed but never slows below normal.
        let cast = Cast::AttackSpeed { clip: 91. / 30., max_scale: Some(1.) };
        let e = b.actor_mut(i);
        let seconds = cast.seconds(e);
        begin_skill(e, "CrossBomb", num(s, "cooldown", 0.), seconds);
        let times = num(p, "times", 2.);
        assert!(
            times >= 1. && times as usize <= ON_ATTACK.len(),
            "CrossBomb fires {times} shells; between 1 and {} are supported",
            ON_ATTACK.len()
        );
        for &t in &ON_ATTACK[..times as usize] {
            let at = cast.at(&b.actors()[i], t);
            on_skill_event(b, i, "CrossBomb", at, shot);
        }
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
