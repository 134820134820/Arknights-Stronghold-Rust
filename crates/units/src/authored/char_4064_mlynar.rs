use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, Calculation, DamageEvent, Flag};

use crate::professions::{librator_charge, set_librator_charge};

const S1: &str = "skchr_mlynar_1";
const S2: &str = "skchr_mlynar_2";
const S3: &str = "skchr_mlynar_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
// Radius of "周围" in tiles, then the refresh interval and buff lifetime of the 游侠 bonus.
const AROUND_RADIUS: f64 = 1.5;
const CHARACTER: &str = "char_4064_mlynar";

#[derive(Debug)]
struct Mlynar {
    nearby_threshold: usize,
    base_scale: f64,
    nearby_scale: f64,
    resistance: f64,
    taunt: f64,
    reflect: f64,
    skill: String,
    trait_up: f64,
    per_kill: f64,
    mark: f64,
}

#[derive(Debug, Default)]
struct Nearby(usize);

#[derive(Debug, Default)]
struct OwnKills {
    hit: Vec<usize>,
    pending: u32,
    kills: u32,
    saved_charge: Option<f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &data["skill"]["bb"];
    let ranger = &data["namedTalents"][0]["bb"];
    let unmoved = &data["namedTalents"][1]["bb"];
    if skill.id == S1 {
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
    } else {
        skill.range = grid(&data["skill"]["rangeGrid"]);
        if skill.id == S2 {
            bat_layered(
                &data["skill"],
                &mut skill.mods,
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
            skill.attack.hits = Some(2);
        } else {
            skill.attack.can_hit_fly = Some(true);
            skill.max_targets = Some(n(bb, "attack@max_target", 1.).max(1.) as usize);
        }
    }
    skill.attack.enabled = true;
    skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
    let taunt = n(unmoved, "taunt_level", 0.);
    if taunt != 0. {
        unit.talents.push(Talent::Permanent {
            key: "mlynar:unmoved".into(),
            mods: vec![("taunt".into(), taunt)],
        });
    }
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(std::sync::Arc::new(Mlynar {
        nearby_threshold: n(ranger, "cnt", 3.) as usize,
        base_scale: n(ranger, "atk_scale_base", 1.),
        nearby_scale: n(ranger, "atk_scale_up", 1.),
        resistance: n(ranger, "damage_resistance", 0.),
        taunt,
        reflect: n(unmoved, "atk_scale", 0.),
        skill: skill.id.clone(),
        trait_up: n(bb, "trait_up", 1.),
        per_kill: n(bb, "per_kill_reduce", 0.),
        mark: n(bb, "atk_scale", 0.),
    }));
    Ok(())
}

fn on_field(actor: &Actor) -> bool {
    actor.is_alive() && !actor.is_hidden()
}

fn ranger(battle: &mut Battle, unit: usize) {
    let actor = &battle.actors()[unit];
    let Some(c) = actor.unit_config::<Mlynar>() else {
        return;
    };
    if !on_field(actor) {
        battle.hold_own(unit, "mlynar:ranger", None);
        return;
    }
    let (x, y) = actor.position();
    let nearby = battle
        .actors()
        .iter()
        .filter(|e| {
            e.is_enemy()
                && on_field(e)
                && !e.flag(Flag::Untargetable)
                && !e.stealthed()
                && e.body_near(x, y, AROUND_RADIUS)
        })
        .count();
    let on = nearby >= c.nearby_threshold && c.resistance > 0.;
    let mods = on.then(|| json!({"dmgTakenMul": 1. - c.resistance}));
    battle.actor_mut(unit).content_mut().get_or_default::<Nearby>().0 = nearby;
    battle.hold_own(unit, "mlynar:ranger", mods);
}

fn leader(battle: &Battle) -> Option<usize> {
    battle
        .actors()
        .iter()
        .position(|a| on_field(a) && a.character_id() == Some(CHARACTER))
}

fn is_kazimierz(actor: &Actor) -> bool {
    super::group_tag::has_group_tag(actor, "kazimierz")
}

fn reflect(battle: &mut Battle, _: usize, buff: &Buff, damage: &DamageEvent, _: f64, _: bool) {
    let Some(enemy) = damage
        .source
        .filter(|&i| battle.actors()[i].is_enemy() && battle.actors()[i].is_alive())
    else {
        return;
    };
    // The preceding injury callback may have changed which copy provides the aura.
    let Some(unit) = buff.source.filter(|&unit| leader(battle) == Some(unit)) else {
        return;
    };
    let actor = &battle.actors()[unit];
    let Some(c) = actor.unit_config::<Mlynar>() else {
        return;
    };
    let mut hit = DamageEvent::new(Some(unit), DamageType::True, actor.attack() * c.reflect);
    hit.ignore_select = true;
    hit.can_dodge = false;
    hit.calculation = Calculation::Precomputed;
    hit.tags = vec!["talent", "reflect"];
    battle.deal_damage(enemy, hit);
}

fn reflection_key(unit: usize) -> String {
    format!("mlynar:reflection:{}", unit + 1)
}

fn sync_reflection(battle: &mut Battle, target: usize, unit: usize, leader: Option<usize>) {
    let actor = &battle.actors()[target];
    let covered =
        leader == Some(unit) && actor.is_operator() && on_field(actor) && is_kazimierz(actor);
    let key = reflection_key(unit);
    let held = actor.buffs().iter().any(|buff| buff.key == key);
    if covered && !held {
        let mut buff = Buff::new(&key, Value::Null);
        buff.source = Some(unit);
        buff.injury.observe = Some(reflect);
        battle.actor_mut(target).put(buff);
    } else if held && !covered {
        battle.actor_mut(target).remove(&key);
    }
}

fn sync_reflections(battle: &mut Battle, unit: usize, target: Option<usize>) {
    let leader = leader(battle);
    if let Some(target) = target {
        sync_reflection(battle, target, unit, leader);
    } else {
        for target in 0..battle.actors().len() {
            if battle.actors()[target].is_operator() {
                sync_reflection(battle, target, unit, leader);
            }
        }
    }
}

// Remembers his own hits until the attack is settled, including hits dealt inside other damage.
fn track_own_damage(b: &mut Battle, unit: usize, target: usize, hit: &DamageEvent) {
    if hit.credit != Some(unit) {
        return;
    }
    let own = !hit.tags.contains(&"hpLoss")
        && (hit.source == Some(unit) && (hit.is_attack || hit.tags.contains(&"mlynarOwn"))
            || !hit.tags.contains(&"mlynarMark")
                && hit
                    .parent
                    .as_ref()
                    .is_some_and(|parent| parent.is_attack || parent.tags.contains(&"mlynarOwn")));
    let tracks = &mut b
        .actor_mut(unit)
        .content_mut()
        .get_or_default::<OwnKills>()
        .hit;
    if own {
        if !tracks.contains(&target) {
            tracks.push(target);
        }
    } else if hit.parent.is_some()
        || (hit.source == Some(unit)
            && (hit.tags.contains(&"reflect") || hit.tags.contains(&"mlynarMark")))
    {
        tracks.retain(|&index| index != target);
    }
}

fn update_ramp(b: &mut Battle, unit: usize) {
    let Some(c) = b.actors()[unit].unit_config::<Mlynar>() else {
        return;
    };
    let kills = b.actors()[unit]
        .content()
        .get::<OwnKills>()
        .map_or(0, |state| state.kills);
    let ramp = librator_charge(b, unit);
    let extra = (ramp * c.trait_up + c.per_kill * f64::from(kills)).max(0.) - ramp;
    if extra == 0. {
        b.actor_mut(unit).remove("mlynar:traitUp");
    } else {
        b.actor_mut(unit)
            .put(Buff::new("mlynar:traitUp", json!({"atkPct":extra})));
    }
}

const MARK: &str = "mlynar:mark:";

fn mark_hit(b: &mut Battle, target: usize, buff: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let (Some(unit), Some(source)) = (buff.source, hit.source) else {
        return;
    };
    let actor = &b.actors()[unit];
    let striker = &b.actors()[source];
    if !on_field(actor)
        || !actor.active
        || !b.actors()[target].alive
        || first_mark(b, target) != Some(unit)
        || !b.body_in_current_range(unit, target)
        || !striker.is_operator()
        || !is_kazimierz(striker)
        || !hit.normal_or_splash()
    {
        return;
    }
    let Some(c) = actor.unit_config::<Mlynar>() else {
        return;
    };
    let mut extra = DamageEvent::new(Some(unit), DamageType::True, actor.attack() * c.mark);
    extra.attack_type = simcore_engine::engine::AttackType::Addition;
    extra.calculation = Calculation::Precomputed;
    extra.is_skill = true;
    extra.parent = Some(Box::new(hit.clone()));
    extra.tags = vec!["skill", "mlynarMark"];
    if unit == source && hit.is_attack {
        extra.tags.push("mlynarOwn");
    }
    b.deal_damage(target, extra);
}

/// Of the marks one enemy holds, the first answers.
fn first_mark(b: &Battle, target: usize) -> Option<usize> {
    b.actors()[target].buffs().iter().find(|f| f.key.starts_with(MARK)).and_then(|f| f.source)
}

fn sync_marks(b: &mut Battle, unit: usize, target: Option<usize>) {
    let actor = &b.actors()[unit];
    let active = on_field(actor) && actor.active;
    let key = format!("{MARK}{}", unit + 1);
    for target in target.map_or(b.operator_count()..b.actors().len(), |i| i..i + 1) {
        let actor = &b.actors()[target];
        let want =
            active && actor.is_enemy() && on_field(actor) && b.body_in_current_range(unit, target);
        let held = actor.buffs().iter().any(|f| f.key == key);
        if want && !held {
            let mut buff = Buff::new(&key, Value::Null);
            buff.source = Some(unit);
            buff.injury.observe = Some(mark_hit);
            b.actor_mut(target).put(buff);
        } else if !want && held {
            b.actor_mut(target).remove(&key);
        }
    }
}

fn taunt(b: &mut Battle, unit: usize) {
    let actor = &b.actors()[unit];
    if let Some(c) = actor.unit_config::<Mlynar>().filter(|c| c.taunt != 0.)
        && !actor.buffs().iter().any(|buf| buf.key == "mlynar:unmoved")
    {
        let mut buff = Buff::new("mlynar:unmoved", json!({"taunt": c.taunt}));
        buff.persist = true;
        b.actor_mut(unit).put(buff);
    }
}

fn install_owned(b: &mut Battle, unit: usize) {
    let c = b.actors()[unit].unit_config::<Mlynar>().unwrap();
    let (reflecting, s2, s3, marking) = (
        c.reflect > 0.,
        c.skill == S2,
        c.skill == S3,
        c.skill == S3 && c.mark > 0.,
    );
    b.hold_aura_on(unit, Watch::ANYONE | Watch::PLACES, move |b| ranger(b, unit));
    taunt(b, unit);

    let hooks = b.hooks_mut();
    hooks
        .on_attack_scale
        .on_owned(unit, 0, false, |b, actor, amount| {
            if b.hook_owner() != Some(actor) {
                return;
            }
            let actor = &b.actors()[actor];
            let c = actor.unit_config::<Mlynar>().unwrap();
            let near = actor.content().get::<Nearby>().map_or(0, |count| count.0);
            *amount *= if near >= c.nearby_threshold {
                c.nearby_scale
            } else {
                c.base_scale
            };
        });
    if reflecting {
        hooks.on_deploy.on_owned(unit, 0, false, |b, _, _| {
            sync_reflections(b, b.hook_owner().unwrap(), None);
        });
        hooks.on_death.on_owned(unit, 0, false, |b, _| {
            sync_reflections(b, b.hook_owner().unwrap(), None);
        });
        hooks.on_tick.watch(unit, Watch::ALLIES, move |b, _| sync_reflections(b, unit, None));
        hooks.on_skill_start.on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                sync_reflections(b, i, None);
            }
        });
        hooks.on_skill_end.on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                sync_reflections(b, i, None);
            }
        });
        hooks
            .on_damage_hit
            .on_owned(unit, 0, false, |b, target, _| {
                if b.actors()[target].is_operator() {
                    sync_reflections(b, b.hook_owner().unwrap(), Some(target));
                }
            });
        sync_reflections(b, unit, None);
    }

    let hooks = b.hooks_mut();
    if s2 || s3 {
        hooks.on_skill_open.on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            b.actor_mut(i).content_mut().insert(OwnKills::default());
            if b.actors()[i].unit_config::<Mlynar>().unwrap().skill == S3 {
                update_ramp(b, i);
            }
        });
        hooks
            .on_damage_taken
            .on_owned(unit, 1000, false, |b, target, event, _| {
                track_own_damage(b, b.hook_owner().unwrap(), target, event);
            });
        hooks
            .on_enemy_death
            .on_owned(unit, 0, false, |b, target, killer| {
                let unit = b.hook_owner().unwrap();
                if killer == Some(unit)
                    && b.actors()[unit].active
                    && let Some(state) = b.actor_mut(unit).content_mut().get_mut::<OwnKills>()
                    && state.hit.contains(&target)
                {
                    state.pending += 1;
                }
            });
        // Update the S3 bonus once the
        // attack finishes, after the strike.
        hooks.on_attack_end.on_owned(unit, 0, false, |b, i| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let s3 =
                b.actors()[i].active && b.actors()[i].unit_config::<Mlynar>().unwrap().skill == S3;
            if let Some(state) = b.actor_mut(i).content_mut().get_mut::<OwnKills>() {
                state.hit.clear();
                if s3 && state.pending > 0 {
                    state.kills += std::mem::take(&mut state.pending);
                    update_ramp(b, i);
                }
            }
        });
    }
    if s2 {
        hooks
            .on_before_skill_cleanup
            .on_owned(unit, 0, false, |b, i| {
                if b.hook_owner() == Some(i)
                    && on_field(&b.actors()[i])
                    && b.actors()[i]
                        .content()
                        .get::<OwnKills>()
                        .is_some_and(|state| state.pending > 0)
                {
                    let charge = librator_charge(b, i);
                    b.actor_mut(i)
                        .content_mut()
                        .get_or_default::<OwnKills>()
                        .saved_charge = Some(charge);
                }
            });
        hooks.on_skill_end.on_owned(unit, -100, false, |b, i, _| {
            if b.hook_owner() == Some(i)
                && let Some(charge) = b
                    .actor_mut(i)
                    .content_mut()
                    .get_mut::<OwnKills>()
                    .and_then(|state| state.saved_charge.take())
            {
                set_librator_charge(b, i, charge);
            }
        });
    }
    if s3 {
        hooks
            .on_before_skill_cleanup
            .on_owned(unit, 0, false, |b, i| {
                if b.hook_owner() == Some(i) {
                    b.actor_mut(i).remove("mlynar:traitUp");
                }
            });
    }
    if marking {
        hooks.on_deploy.on_owned(unit, 0, false, |b, _, _| {
            sync_marks(b, b.hook_owner().unwrap(), None);
        });
        hooks.on_death.on_owned(unit, 0, false, |b, _| {
            sync_marks(b, b.hook_owner().unwrap(), None);
        });
        hooks.on_tick.watch(unit, Watch::ANYONE, |b, _| {
            sync_marks(b, b.hook_owner().unwrap(), None);
        });
        hooks.on_skill_start.on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                sync_marks(b, i, None);
            }
        });
        hooks
            .on_before_skill_cleanup
            .on_owned(unit, 0, false, |b, i| {
                if b.hook_owner() == Some(i) {
                    sync_marks(b, i, None);
                }
            });
        hooks
            .on_damage_hit
            .on_owned(unit, 0, false, |b, target, _| {
                if b.actors()[target].is_enemy() {
                    sync_marks(b, b.hook_owner().unwrap(), Some(target));
                }
            });
        hooks
            .on_enemy_spawn
            .on_owned(unit, 101, false, |b, enemy, _| {
                sync_marks(b, b.hook_owner().unwrap(), Some(enemy));
            });
        sync_marks(b, unit, None);
    }
}
