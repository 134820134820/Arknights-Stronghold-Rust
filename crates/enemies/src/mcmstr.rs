use super::helpers::area_allies;
use super::*;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::Status;
#[derive(Clone, Debug)]
pub(super) struct Params {
    rage: f64,
    duration: f64,
    bomb: f64,
    stun: f64,
    speed: f64,
    def: Option<f64>,
    res: Option<f64>,
    burn: f64,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let b = &input.skill("bomb[reborning]")["bb"];
    Params {
        rage: input.talent_or("combat.attack@mcmstr_rage_attack.atk_scale", 1.),
        duration: input.talent_or("reborn.duration", 0.),
        bomb: num(b, "atk_scale", 0.),
        stun: num(b, "stun", 0.),
        speed: input.talent_or("bird_run.move_speed", 0.),
        def: input.talent("bird_run.def"),
        res: input.talent("bird_run.magic_resistance"),
        burn: input.talent_or("bird_run.damage", 0.),
    }
}
#[derive(Debug)]
struct Reborn;
#[derive(Debug, Default)]
struct PilotClock(Beat);
fn pilot(e: &mut Actor, p: &Params) {
    // Running grants flat bonuses of 0.7 movement
    // speed, 30 resistance and 200 defense.
    // Each bonus adds to the corresponding base stat.
    let mut f = Buff::new(
        "ab:pilot",
        json!({"moveFlat":p.speed,"defFlat":p.def.unwrap_or(0.),"resFlat":p.res.unwrap_or(0.)}),
    );
    f.flags = json!({"unblockable":true});
    f.persist = true;
    e.put(f);
    e.set_full();
    e.clear_route();
    e.reset_attack_cooldown();
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|e, _| EnemyAttackProfile {
        no_air_targets: true,
        radius: Some(e.enemy_definition().unwrap().range_radius.max(2.5)),
        suppress: e.content().get::<Reborn>().is_some(),
        ..Default::default()
    }),
    prepare_strike: Some(|b, i, a, _, p| {
        if b.actors()[i].blocker().is_some() {
            p.attack_scale = a.config::<Params>().unwrap().rage;
        }
    }),
    splash: Some(flking::splash),
    prevent_death: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        if b.actors()[i].content().get::<Reborn>().is_some() {
            return false;
        }
        b.actor_mut(i).content_mut().insert(Reborn);
        b.actor_mut(i).clear_unbalance();
        b.cleanse_enemy_rebirth(i);
        b.actor_mut(i).set_enemy_hp(1.);
        let (x, y) = b.actors()[i].position();
        let (scale, stun) = (p.bomb, p.stun);
        b.after_effect(2.17, false, move |b| {
            if !b.actors()[i].alive {
                return;
            }
            let targets: Vec<_> = area_allies(b, i, x, y, 3.).filter(|&j| !b.actors()[j].is_flying()).collect();
            for j in targets {
                helpers::hurt(
                    b,
                    Some(i),
                    j,
                    b.actors()[i].attack() * scale,
                    DamageType::Phys,
                    DamagePath::Melee,
                    AttackType::Normal,
                );
                if stun > 0. && b.actors()[j].alive {
                    b.status(i, j, Status::Stun, stun);
                }
            }
        });
        if p.duration > 0. {
            let mut f = Buff::new("ab:reborn", Value::Null);
            f.persist = true;
            f.left = p.duration;
            f.flags = json!({"invulnerable":true,"untargetable":true,"unblockable":true,"noMove":true,"stun":true});
            b.actor_mut(i).put(f);
        } else {
            pilot(b.actor_mut(i), p);
        }
        true
    }),
    buff_expired: Some(|b, i, a, key| {
        if key == "ab:reborn" && b.actors()[i].alive {
            pilot(b.actor_mut(i), a.config::<Params>().unwrap());
        }
    }),
    buff_tick: Some(|b, i, a, key| {
        let dt = b.dt();
        if key != "ab:pilot" {
            return;
        }
        let elapsed = &mut b
            .actor_mut(i)
            .content_mut()
            .get_or_default::<PilotClock>()
            .0;
        if !elapsed.advance(dt, Cadence::delayed(1.)) {
            return;
        }
        let dmg = a.config::<Params>().unwrap().burn;
        if dmg > 0. {
            let mut hit = DamageEvent::classified(
                None, DamageType::True, dmg,
                DamagePath::NotApplicable,
                AttackType::Buff,
            );
            // The running form takes periodic damage.
            hit.tags = vec![
                "enemyAbility",
                "pilotBurn",
                simcore_engine::engine::DAMAGE_WITHOUT_MODIFY,
            ];
            b.deal_damage(i, hit);
        }
    }),
    ..Hooks::EMPTY
};
