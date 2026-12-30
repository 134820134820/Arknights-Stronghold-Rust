use super::helpers::missile;
use super::skill_sp::{self, SpSkill};
use super::*;
use simcore_engine::engine::EnemyShotTarget;

/// The sandstorm has a 2.066667 s animation that attack speed can shorten but never lengthen, and fires
/// 1.466667 s in.
const STORM_CLIP: f64 = 62. / 30.;
const STORM_ON_ATTACK: f64 = 44. / 30.;
/// Flight speed of the sandstorm, in tiles per second.
const STORM_SPEED: f64 = 10.;
/// The piercing strike has a 1.133333 s animation that attack speed can shorten or lengthen. It first strikes
/// 0.366667 s in, then every 0.2 s; all of these scale with the animation.
const PIERCE_CLIP: f64 = 34. / 30.;
const PIERCE_ON_ATTACK: f64 = 11. / 30.;
const PIERCE_DELTA: f64 = 0.2;
const PIERCE_TARGETS: usize = 1;

#[derive(Clone, Debug)]
pub(super) struct Params {
    /// The sandstorm, then the piercing strike.
    skills: [SpSkill; 2],
    rebirth: f64,
    res: f64,
    killer: Value,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        // Each form's skill has its own timer, running from birth, and neither has a cooldown. The reborn form's skill
        // is therefore ready at once; only the shared SP cost of 3 spaces the casts.
        skills: ["ironsandstorm", "armorpiercing"].map(|key| SpSkill::read(&input, key)),
        rebirth: input.talent_or("reborn.duration", 0.),
        res: input.talent_or("enhance.magic_resistance", 0.),
        killer: json!({
            "defFlat": input.talent_or("enhance.def", 0.),
            "atkFlat": input.talent_or("enhance.atk", 0.),
            "batPct": input.talent_or("enhance.base_attack_time", 0.),
            "moveFlat": input.talent_or("enhance.move_speed", 0.),
        }),
    }
}

#[derive(Debug, Default)]
struct Warden {
    reborn: bool,
    killer: bool,
}

fn finish(battle: &mut Battle, i: usize, p: &Params) {
    let actor = battle.actor_mut(i);
    actor.content_mut().get_mut::<Warden>().unwrap().killer = true;
    // Rebirth empties SP and switches to the second form.
    skill_sp::clear(actor);
    actor.set_enemy_attack_form(DamageType::Phys, true);
    actor.switch_enemy_mode(1);
    actor.remove("ab:warden");
    let mut mods = p.killer.clone();
    let bat = actor.enemy_definition().unwrap().bat;
    mods["batPct"] = json!(num(&mods, "batPct", 0.) / bat);
    let mut buff = Buff::new("ab:killer", mods);
    buff.persist = true;
    actor.put(buff);
    actor.finish_enemy_rebirth(1.);
    confinement::free_all_prisoners(battle);
}

/// The sandstorm fires a shot at each target, dealing Arts damage at 100% ATK and stunning for `stun` seconds
/// on hit.
fn cast_storm(b: &mut Battle, i: usize, skill: &SpSkill, targets: Vec<usize>) -> f64 {
    let cast = Cast::AttackSpeed { clip: STORM_CLIP, max_scale: Some(1.) };
    let seconds = skill.cast(b.actor_mut(i), cast);
    let stun = simcore_model::json::number(&skill.bb()["stun"]).expect("the sandstorm has no value stun");
    on_skill_event(b, i, skill.timer(), cast.at(&b.actors()[i], STORM_ON_ATTACK), move |b| {
        let shot = b.payload(i);
        for &target in &targets {
            b.enemy_projectile(i, EnemyShotTarget::Homing(target), STORM_SPEED, false, move |b, hit, _, _| {
                let Some(target) = hit.filter(|&j| b.actors()[j].is_alive()) else {
                    return;
                };
                missile(b, shot, target, 1., DamageType::Arts);
                if b.actors()[target].is_alive() {
                    shot.status(b, target, Status::Stun, stun);
                }
            });
        }
    });
    seconds
}

/// The piercing strike hits its targets `times` times for physical damage at 100% ATK, ignoring `def_penetrate` of
/// their DEF.
fn cast_pierce(b: &mut Battle, i: usize, skill: &SpSkill, targets: Vec<usize>) -> f64 {
    let cast = Cast::AttackSpeed { clip: PIERCE_CLIP, max_scale: None };
    let seconds = skill.cast(b.actor_mut(i), cast);
    let bb = skill.bb();
    let times = simcore_model::json::number(&bb["times"]).expect("the piercing strike has no value times") as u32;
    let penetrate = simcore_model::json::number(&bb["def_penetrate"]).expect("the piercing strike has no value def_penetrate");
    for k in 0..times {
        let at = cast.at(&b.actors()[i], PIERCE_ON_ATTACK + PIERCE_DELTA * f64::from(k));
        let targets = targets.clone();
        on_skill_event(b, i, skill.timer(), at, move |b| {
            for &target in &targets {
                if !b.actors()[target].is_alive() {
                    continue;
                }
                let mut hit = DamageEvent::classified(
                    Some(i), DamageType::Phys, b.actors()[i].attack(),
                    DamagePath::Melee,
                    AttackType::Normal,
                );
                hit.def_ignore_pct = penetrate;
                hit.is_skill = true;
                hit.tags = vec!["enemyAbility", "armorPiercing"];
                b.deal_damage(target, hit);
            }
        });
    }
    seconds
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        actor.set_enemy_attack_form(DamageType::Arts, false);
        actor.content_mut().insert(Warden::default());
        let mut buff = Buff::new(
            "ab:warden",
            json!({"resFlat": ability.config::<Params>().unwrap().res}),
        );
        buff.persist = true;
        actor.put(buff);
    }),
    after_attack: Some(|b, i, _, targets, _| skill_sp::on_attack(b, i, targets)),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let killer = b.actors()[i].content().get::<Warden>().unwrap().killer;
        a.config::<Params>().unwrap().skills[usize::from(killer)].tick(b.actor_mut(i));
    }),
    // Both skills pick their own targets: ground allies within the current form's range, the blocker first.
    // The sandstorm takes up to `max_target` of them, the piercing strike up to two.
    attack_turn: Some(|b, i, a, _| {
        let p = a.config::<Params>()?;
        let killer = b.actors()[i].content().get::<Warden>()?.killer;
        let skill = &p.skills[usize::from(killer)];
        let e = &b.actors()[i];
        if !skill.available(e, b.time()) {
            return None;
        }
        let count = if killer {
            PIERCE_TARGETS
        } else {
            simcore_model::json::number(&skill.bb()["max_target"]).expect("the sandstorm has no value max_target") as usize
        };
        let targets: Vec<usize> = b
            .enemy_skill_targets(i, skill.select_radius(e, 1., false))
            .into_iter()
            .filter(|&j| !b.actors()[j].is_flying())
            .take(count)
            .collect();
        if targets.is_empty() {
            return None;
        }
        Some(if killer { cast_pierce(b, i, skill, targets) } else { cast_storm(b, i, skill, targets) })
    }),
    prevent_death: Some(|battle, i, ability| {
        let state = battle
            .actor_mut(i)
            .content_mut()
            .get_mut::<Warden>()
            .unwrap();
        if state.reborn {
            return false;
        }
        state.reborn = true;
        let p = ability.config::<Params>().unwrap();
        start_rebirth(battle, i, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle, i, p);
        }
        true
    }),
    buff_expired: Some(|battle, i, ability, key| {
        if key == "ab:reborn" && battle.actors()[i].is_alive() {
            finish(battle, i, ability.config::<Params>().unwrap());
        }
    }),
    ..Hooks::EMPTY
};
