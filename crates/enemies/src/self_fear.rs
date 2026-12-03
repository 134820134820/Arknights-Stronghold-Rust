use super::*;
#[derive(Debug)]
pub(super) struct Params {
    fear: f64,
    speed: f64,
    duration: f64,
    roar: Value,
    stolen_rounds: Option<usize>,
}
#[derive(Debug)]
struct Feared;
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    Params {
        fear: a.talent_or("SelfFear.fear", 0.),
        speed: a.talent_or("SelfFear.move_speed", 0.),
        duration: a.talent_or("SelfFear.speed_duration", 0.),
        roar: a.skill("Roar").clone(),
        stolen_rounds: (a.key == "enemy_10084_hlegle")
            .then(|| a.talent_or("DamageOrBullet.attack@minus_bullet", 1.) as usize),
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|b, i, a, _, _| {
        let Some(p) = a.config::<Params>() else {
            return;
        };
        let e = b.actor_mut(i);
        if e.content().get::<Feared>().is_some() || e.effective_hp_ratio() >= 0.5 {
            return;
        }
        e.content_mut().insert(Feared);
        b.status(i, i, Status::Fear, p.fear);
        if p.speed > 0. && p.duration > 0. {
            let mut f = Buff::new("ab:fearRun", json!({"moveMul":p.speed}));
            // hlbird_t[self_fear] / hlegle_t[self_fear]: [self_speed_up] has only the MOVE_SPEED FINAL_SCALER and no
            // abnormal flag; being unblockable comes from the fear status itself.
            f.left = p.duration;
            b.actor_mut(i).put(f);
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let Some(p) = a.config::<Params>() else {
            return;
        };
        let s = &p.roar;
        if s.is_null()
            || !tick_cooldown(b.actor_mut(i), num(s, "initCooldown", 0.))
            || !b.actors()[i].can_cast_enemy_skill(b.time(), true)
        {
            return;
        }
        b.actor_mut(i)
            .content_mut()
            .insert(SkillCooldown(num(s, "cooldown", 0.).max(DT)));
        for j in 0..b.actors().len() {
            if b.enemy_area_selectable(i, j) && !b.actors()[j].is_flying() {
                let e = b.actor_mut(j);
                let span = num(&s["bb"], "duration", 0.);
                if let Some(mut old) = e.buffs().iter().find(|v| v.key == "ab:roar").cloned() {
                    old.left = old.left.max(span);
                    e.put(old);
                } else {
                    let mut f =
                        Buff::new("ab:roar", json!({"aspd":num(&s["bb"],"attack_speed",0.)}));
                    f.left = span;
                    e.put(f);
                }
            }
        }
    }),
    attack_profile: Some(|_, a| EnemyAttackProfile {
        no_air_targets: a
            .config::<Params>()
            .is_some_and(|p| p.stolen_rounds.is_some()),
        ..Default::default()
    }),
    hit_out: Some(|b, _, target, a, damage| {
        let Some(rounds) = a.config::<Params>().and_then(|p| p.stolen_rounds) else {
            return;
        };
        let actor = &b.actors()[target];
        if !damage.is_attack || !actor.ammo_skill_running() || actor.skill_rounds() == 0 {
            return;
        }
        if b.spend_skill_ammo(target, rounds, None) {
            b.end_skill(target);
        }
        damage.cancel = true;
    }),
    ..Hooks::EMPTY
};
