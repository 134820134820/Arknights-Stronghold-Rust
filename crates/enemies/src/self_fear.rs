use super::*;
#[derive(Clone, Debug)]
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
/// The roar lowers the attack speed of every ground unit it can select.
fn roar(b: &mut Battle, i: usize, span: f64, aspd: f64) {
    for j in 0..b.actors().len() {
        if b.enemy_area_selectable(i, j) && !b.actors()[j].is_flying() {
            let e = b.actor_mut(j);
            if let Some(mut old) = e.buffs().iter().find(|v| v.key == "ab:roar").cloned() {
                old.left = old.left.max(span);
                e.put(old);
            } else {
                let mut f = Buff::new("ab:roar", json!({"aspd": aspd}));
                f.left = span;
                e.put(f);
            }
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        let Some(p) = a.config::<Params>() else {
            return;
        };
        let (fear, speed, duration) = (p.fear, p.speed, p.duration);
        b.hooks_mut().on_hp_tick(i, move |b, i, ratio| {
            if ratio > 0.5 + 1e-9 || b.actors()[i].content().get::<Feared>().is_some() {
                return;
            }
            b.actor_mut(i).content_mut().insert(Feared);
            b.status(i, i, Status::Fear, fear);
            if speed > 0. && duration > 0. {
                let mut f = Buff::new("ab:fearRun", json!({"moveMul":speed}));
                f.left = duration;
                b.actor_mut(i).put(f);
            }
        });
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        if let Some(s) = a.config::<Params>().map(|p| &p.roar).filter(|s| !s.is_null()) {
            tick_skill(b.actor_mut(i), "Roar", num(s, "initCooldown", 0.));
        }
    }),
    // The roar needs no target.
    attack_turn: Some(|b, i, a, _| {
        let s = &a.config::<Params>()?.roar;
        let e = &b.actors()[i];
        if s.is_null() || !skill_turn::ready(e, "Roar", num(s, "initCooldown", 0.)) || !can_cast_skill(e, b.time(), "Roar") {
            return None;
        }
        // The cast lasts 2.166667 s and the roar lands 1 s into it.
        let cast = Cast::Clip(65. / 30.);
        let e = b.actor_mut(i);
        let seconds = cast.seconds(e);
        begin_skill(e, "Roar", num(s, "cooldown", 0.), seconds);
        let (span, aspd) = (num(&s["bb"], "duration", 0.), num(&s["bb"], "attack_speed", 0.));
        let at = cast.at(e, 1.);
        on_skill_event(b, i, "Roar", at, move |b| roar(b, i, span, aspd));
        Some(seconds)
    }),
    attack_profile: Some(|_, a| EnemyAttackProfile {
        no_air_targets: a
            .config::<Params>()
            .is_some_and(|p| p.stolen_rounds.is_some()),
        ..Default::default()
    }),
    // Against a unit whose ammo skill is running, the hit steals rounds instead of dealing damage.
    // It still counts as an attack, but the stolen rounds do not count as ammo used.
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
