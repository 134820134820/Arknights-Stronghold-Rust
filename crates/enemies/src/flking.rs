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
/// While it is up every operator has half its ATK and DEF, and one that falls waits twice as long.
fn hold_tombstone(b: &mut Battle, i: usize) {
    let up = b.actors()[i].is_alive();
    let wants = |b: &Battle, j: usize| {
        let u = &b.actors()[j];
        up && !u.is_enemy() && u.is_alive() && !u.is_device()
    };
    let all = 0..b.actors().len();
    let stats = || json!({"atkMul":0.5,"defMul":0.5});
    b.lease_strongest(all.clone(), "ab:tombstone", i, 0.5, wants, |_, _| stats());
    b.lease_aura(all, "ab:tombRedeploy", None, Some(i), wants, || {
        let mut redeploy = Buff::new("ab:tombRedeploy", json!({"redeployMul":2}));
        redeploy.source = Some(i);
        redeploy.persist = true;
        redeploy
    });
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
    spawn: Some(|b, i, _| b.hold_aura_on(i, Watch::ANYONE, move |b| hold_tombstone(b, i))),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        b.add_dp(None, -0.5 * b.dp_rate() * DT);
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
