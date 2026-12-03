use super::*;
#[derive(Debug)]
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
#[derive(Debug, Default)]
pub(super) struct Splash(pub bool);
pub(super) fn splash(b: &mut Battle, i: usize, j: usize, scale: f64, kind: DamageType) {
    if !b.actors()[i].content().get::<Splash>().is_some_and(|v| v.0) {
        return;
    }
    let (r, c) = b.actors()[j].tile();
    let area: Vec<_> = (0..b.actors().len())
        .filter(|&k| {
            let (y, x) = b.actors()[k].tile();
            k != j && b.enemy_area_selectable(i, k) && (r - y).abs().max((c - x).abs()) <= 1
        })
        .collect();
    for k in area {
        helpers::enemy_hit(b, Some(i), k, b.actors()[i].attack() * scale, kind, &["splash"]);
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    prepare_strike: Some(|b, i, a, _, p| {
        let ranged = b.actors()[i].blocker().is_none();
        b.actor_mut(i).content_mut().insert(Splash(ranged));
        p.attack_scale = if ranged {
            a.config::<Params>().unwrap().scale
        } else {
            1.
        };
    }),
    hit_out: Some(|b, i, j, ability, event| {
        if event.is_attack
            && let Some(params) = ability.config::<Params>()
        {
            splash(b, i, j, params.scale, event.kind);
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        if half_second_pulse(b.actor_mut(i)) {
            for u in b
                .actors_mut()
                .iter_mut()
                .filter(|u| !u.is_enemy() && u.is_alive() && !u.is_device())
            {
                let mut stat = Buff::new("ab:tombstone", json!({"atkMul":0.5,"defMul":0.5}));
                stat.left = 0.6;
                u.put(stat);
                let mut redeploy = Buff::new("ab:tombRedeploy", json!({"redeployMul":2}));
                redeploy.left = 0.6;
                redeploy.persist = true;
                u.put(redeploy);
            }
        }
        b.add_dp(None, -0.5 * b.dp_rate() * DT);
        let now = b.time();
        let e = b.actor_mut(i);
        let skill = &a.config::<Params>().unwrap().skill;
        if !skill.is_null()
            && tick_cooldown(e, num(skill, "initCooldown", 0.))
            && e.can_cast_enemy_skill(now, false)
        {
            e.content_mut()
                .insert(SkillCooldown(num(skill, "cooldown", 0.).max(DT)));
            let mut shield = Buff::new("ab:tombShield", Value::Null);
            shield.persist = true;
            shield.set_absorption(e.effective_max_hp() * num(&skill["bb"], "hp_ratio", 0.));
            e.put(shield);
        }
    }),
    ..Hooks::EMPTY
};
