use super::*;
#[derive(Clone, Debug)]
pub(super) struct Params {
    skill: Value,
    scale: f64,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill("refreshshield").clone(),
        scale: input.talent_or("atkdown.atk_scale", 1.),
    }
}
/// It takes its burning form at this share of its life or less.
const IGNITE: f64 = 0.9;

pub(super) fn around(b: &Battle, shot: Landing) -> Vec<usize> {
    let (x, y) = shot.point;
    let (r, c) = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
    (0..b.actors().len())
        .filter(|&k| {
            let (y, x) = b.actors()[k].tile();
            Some(k) != shot.main_target() && b.enemy_area_selectable(shot.source(b), k)
                && (r - y).abs().max((c - x).abs()) <= 1
        })
        .collect()
}

pub(super) fn splash(b: &mut Battle, shot: Landing, kind: DamageType, _: &EnemyAbility) {
    for k in around(b, shot) {
        helpers::shell_hit(b, shot, k, kind, AttackType::Splash);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    prepare_strike: Some(|_, _, a, _, p| {
        if p.ranged {
            p.attack_scale = a.config::<Params>().unwrap().scale;
        }
    }),
    splash: Some(splash),
    spawn: Some(|b, i, _| {
        helpers::low_hp_mode(b, i, IGNITE);
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let skill = &a.config::<Params>().unwrap().skill;
        if !skill.is_null() {
            tick_skill(b.actor_mut(i), "refreshshield", num(skill, "initCooldown", 0.));
        }
    }),
    // refreshshield needs no target.
    attack_turn: Some(|b, i, a, _| {
        let skill = &a.config::<Params>().unwrap().skill;
        let e = &b.actors()[i];
        if skill.is_null()
            || !skill_turn::ready(e, "refreshshield", num(skill, "initCooldown", 0.))
            || !can_cast_skill(e, b.time(), "refreshshield")
        {
            return None;
        }
        // The cast lasts 0.933333 s and the shield comes up 0.3 s in.
        let cast = Cast::Clip(28. / 30.);
        let e = b.actor_mut(i);
        let seconds = cast.seconds(e);
        begin_skill(e, "refreshshield", num(skill, "cooldown", 0.), seconds);
        let (at, ratio) = (cast.at(e, 0.3), num(&skill["bb"], "hp_ratio", 0.));
        on_skill_event(b, i, "refreshshield", at, move |b| {
            let e = b.actor_mut(i);
            let mut shield = Buff::new("ab:tombShield", Value::Null);
            shield.persist = true;
            shield.set_absorption(e.effective_max_hp() * ratio);
            e.put(shield);
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
