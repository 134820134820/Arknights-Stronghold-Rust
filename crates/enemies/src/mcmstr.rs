use super::helpers::area_allies;
use super::*;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::Status;
#[derive(Debug)]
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
struct PilotClock(f64);
fn pilot(e: &mut Actor, p: &Params) {
    // Prefab enemy_1512_mcmstr mcmstr_state_2_run: attributeModifiers MOVE_SPEED, MAGIC_RESISTANCE, DEF, all
    // formulaItem 0 (ADDITION) from the blackboard (bird_run.move_speed 0.7, magic_resistance 30, def 200): added to
    // the base, not a speed factor nor a replacement value.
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
        let ranged = b.actors()[i].blocker().is_none();
        b.actor_mut(i).content_mut().insert(flking::Splash(ranged));
        p.attack_scale = if ranged {
            1.
        } else {
            a.config::<Params>().unwrap().rage
        };
    }),
    hit_out: Some(|b, i, j, _, event| {
        if event.is_attack {
            flking::splash(b, i, j, 1., event.kind);
        }
    }),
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
            let targets: Vec<_> = area_allies(b, i, x, y, 3.).collect();
            for j in targets {
                helpers::hurt(
                    b,
                    Some(i),
                    j,
                    b.actors()[i].attack() * scale,
                    DamageType::Phys,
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
        if key != "ab:pilot" {
            return;
        }
        let elapsed = &mut b
            .actor_mut(i)
            .content_mut()
            .get_or_default::<PilotClock>()
            .0;
        *elapsed += DT;
        if *elapsed < 1. - 1e-9 {
            return;
        }
        *elapsed -= 1.;
        let dmg = a.config::<Params>().unwrap().burn;
        if dmg > 0. {
            let mut hit = DamageEvent::new(None, DamageType::True, dmg);
            // mcmstr_state_2_run: template periodic_damage_without_modify_no_fx (_damageWithoutModify, a label only).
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
