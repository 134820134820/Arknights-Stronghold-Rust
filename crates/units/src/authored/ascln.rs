use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Battle, Buff, DamageEvent,
    DeathReason, HealOptions,
};

const S1: &str = "skchr_ascln_1";
const S2: &str = "skchr_ascln_2";
const S3: &str = "skchr_ascln_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const DREAD: &str = "ascln:dread";
const HEAL: &str = "ascln:heal";
const SHADOW: &str = "talent:ascln:shadow";

#[derive(Clone, Copy, Debug)]
struct Ascalon {
    duration: f64,
    interval: f64,
    ratio: f64,
    cap: f64,
    slow: f64,
    heal: f64,
    speed: f64,
    high_bonus: f64,
    high_count: usize,
    range_slow: f64,
    radius: f64,
    module_slow: f64,
    miss_phys: f64,
    miss_arts: f64,
    miss_heal: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let hidden = &d["moduleTalents"];
    if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.hits = Some(2);
    } else {
        skill.kind = SkillKind::Duration;
        attack_bonus(skill, bb);
        if skill.id == S3 {
            push_mod(
                &mut skill.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            push_mod(&mut skill.mods, "taunt", n(bb, "taunt_level", 0.));
            skill.range = grid(&d["skill"]["rangeGrid"]);
        }
    }

    let interval = n(t0, "interval", 1.);
    if n(t1, "attack_speed", 0.) != 0. || n(t1, "attack_speed_add", 0.) != 0. {
        // 噬光残影 comes before the bonds' buffs. Its value needs the stage, so this holds its place and the
        // roster setup fills it in (shadow, at_install).
        u.talents.push(Talent::Permanent {
            key: SHADOW.into(),
            mods: Vec::new(),
        });
    }
    u.kit_config = Some(std::sync::Arc::new(Ascalon {
        duration: n(t0, "debuff_duration", 25.),
        interval: if interval > 0. { interval } else { 1. },
        ratio: n(t0, "atk_ratio", 0.),
        cap: n(t0, "max_stack_cnt", 3.).floor().max(1.),
        slow: n(t0, "move_speed", 0.).abs(),
        heal: n(t0, "hp_ratio", 0.),
        speed: n(t1, "attack_speed", 0.),
        high_bonus: n(t1, "attack_speed_add", 0.),
        high_count: n(t1, "cnt", 1.).floor().max(1.) as usize,
        range_slow: if skill.id == S2 {
            n(bb, "move_speed", 0.).abs()
        } else {
            0.
        },
        radius: if skill.id == S2 {
            n(bb, "range_radius", 1.3)
        } else {
            0.
        },
        module_slow: n(hidden, "move_speed", 0.),
        miss_phys: n(bb, "attack@damage_hitrate_physical", 0.).abs(),
        miss_arts: n(bb, "attack@damage_hitrate_magical", 0.).abs(),
        miss_heal: n(bb, "attack@hp_ratio", 0.),
    }));
    Ok(())
}

fn shadow(b: &mut Battle, i: usize, (r, c): (i32, i32), cfg: Ascalon, at_install: bool) {
    // A neighbouring high tile outside the playable field counts too.
    let count = [(r + 1, c), (r - 1, c), (r, c + 1), (r, c - 1)]
        .into_iter()
        .filter(|&tile| b.battlefield().terrain_high(tile))
        .count();
    let aspd = cfg.speed
        + if count >= cfg.high_count {
            cfg.high_bonus
        } else {
            0.
        };
    let held = b.actors()[i]
        .buffs()
        .iter()
        .find(|buff| buff.key == SHADOW)
        .map(|buff| buff.seq);
    if aspd != 0. {
        let mut buff = Buff::new(SHADOW, json!({"aspd": aspd}));
        buff.persist = true;
        if at_install && let Some(seq) = held {
            buff.seq = seq; // the instance configure placed
        }
        b.actor_mut(i).put(buff);
    } else if at_install && held.is_some() {
        b.actor_mut(i).remove(SHADOW); // no buff at install
    }
}

fn dread_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let src = &b.actors()[i];
    if !src.alive || src.hidden {
        b.actor_mut(j).remove_by_seq(buff.seq);
    } else if let Some(cfg) = src.unit_config::<Ascalon>().filter(|c| c.ratio > 0.) {
        let mut hit = DamageEvent::classified(
            Some(i),
            DamageType::Arts,
            src.attack() * cfg.ratio * ticker.data,
            DamagePath::Melee,
            AttackType::Buff,
        );
        hit.tags = vec!["talent", "dot", DREAD];
        b.deal_damage(j, hit);
    }
}

/// All copies of 阿斯卡纶 add layers to the first stack. Its source determines the damage and slow.
fn add_dread(b: &mut Battle, i: usize, j: usize, cfg: Ascalon, spread: bool) {
    let target = &b.actors()[j];
    if !target.alive || target.hp() <= 0. || cfg.duration <= 0. {
        return;
    }
    let old = target.buffs().iter().find(|f| f.key == DREAD);
    let owner = old.and_then(|f| f.source).unwrap_or(i);
    let duration = cfg.duration;
    let cfg = b.actors()[owner].unit_config::<Ascalon>().copied().unwrap_or(cfg);
    let mut clock = old.and_then(|buff| buff.ticker).unwrap_or(Cadence::delayed(cfg.interval).ticker(0., dread_tick));
    clock.data = (clock.data + 1.).min(cfg.cap);
    let slow = cfg.slow * clock.data;
    let mods = if old.map_or(spread, |old| old.mods().get("movePct").is_some()) {
        json!({"movePct": -slow})
    } else {
        json!({"moveMul": (1. - slow).max(0.)})
    };
    let mut buff = Buff::new(DREAD, mods);
    if let Some(old) = old {
        // Keep the tick clock and attachment order when a hit refreshes the debuff.
        buff.seq = old.seq;
    }
    buff.ticker = Some(clock);
    buff.source = Some(owner);
    buff.left = duration;
    b.actor_mut(j).extend_periodic(buff);
}

/// The module's mark is a STACK buff beside the dread, so it has a first holder of its own.
fn mark_heal(b: &mut Battle, i: usize, j: usize, cfg: Ascalon) {
    let target = &b.actors()[j];
    if cfg.heal <= 0. || cfg.duration <= 0. || !target.alive || target.hp() <= 0. {
        return;
    }
    let mut buff = Buff::new(HEAL, serde_json::Value::Null);
    buff.source = Some(i);
    buff.left = cfg.duration;
    b.actor_mut(j).put_or_extend(buff);
}

fn slow(b: &mut Battle, i: usize, value: f64) {
    let on = b.actors()[i].alive && !b.actors()[i].hidden && b.actors()[i].active;
    let foes = b.aura_foes(i, "ascln:s2slow", on, |e| !e.is_target_free());
    b.lease_on(&foes, "ascln:s2slow", i, value, || json!({"moveMul": (1. - value).max(0.)}));
}

fn s3_active(actor: &Actor) -> bool {
    actor.is_alive()
        && !actor.is_hidden()
        && actor.active
        && actor.skill_definition().is_some_and(|s| s.id == S3)
}

fn heal_self(battle: &mut Battle, owner: usize, ratio: f64) {
    let amount = battle.actors()[owner].max_hp() * ratio;
    battle.heal_with_options(owner, owner, amount, HealOptions::SELF);
}

#[derive(Debug, Default)]
struct MissOwners(Vec<usize>);

fn cloak(battle: &Battle, enemy: usize, kind: DamageType) -> f64 {
    let Some(MissOwners(owners)) = battle.content().get::<MissOwners>() else {
        return 0.;
    };
    if battle.actors()[enemy].is_flying() {
        return 0.;
    }
    owners
        .iter()
        .filter_map(|&i| {
            let unit = &battle.actors()[i];
            let config = unit.unit_config::<Ascalon>()?;
            (s3_active(unit) && battle.body_in_current_range(i, enemy))
                .then_some(config)
        })
        .min_by(|a, b| (a.miss_arts + a.miss_phys).total_cmp(&(b.miss_arts + b.miss_phys)))
        .map_or(0., |c| if kind == DamageType::Arts { c.miss_arts } else { c.miss_phys })
}

fn cloak_heal(battle: &mut Battle, target: usize) {
    let unit = &battle.actors()[target];
    if s3_active(unit)
        && let Some(config) = unit.unit_config::<Ascalon>()
        && config.miss_heal > 0.
    {
        heal_self(battle, target, config.miss_heal);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_landing.to_kit::<Ascalon>(0, false, |b, target, hit, _| {
        if hit.missed && hit.cancel {
            cloak_heal(b, target);
        }
    });
    h.on_roster_setup.on(0, false, |b| {
        for i in b.initial_roster() {
            let a = &b.actors()[i];
            if let Some(cfg) = a.unit_config::<Ascalon>().copied() {
                shadow(b, i, a.home_tile(), cfg, true);
            }
        }
    });
    h.install_unit.on(0, false, |b, i| {
        let a = &b.actors()[i];
        let Some(cfg) = a.unit_config::<Ascalon>().copied() else {
            return;
        };
        if a.skill_definition().is_some_and(|s| s.id == S3)
            && (cfg.miss_phys > 0. || cfg.miss_arts > 0.)
        {
            if b.content().get::<MissOwners>().is_none() {
                b.lower_base_accuracy(cloak);
            }
            b.content_mut().get_or_default::<MissOwners>().0.push(i);
        }
        if cfg.module_slow < 0. {
            let key = format!("ascln:ambx#{}", i + 1);
            b.hold_aura_on(i, Watch::ANYONE, move |b| {
                let on = b.actors()[i].alive && !b.actors()[i].hidden;
                let foes = b.aura_foes(i, "ascln:ambx", on, |e| !e.is_target_free() && !e.is_flying());
                b.lease_on(&foes, &key, i, cfg.module_slow, || {
                    json!({"moveMul": (1. + cfg.module_slow).max(0.)})
                });
            });
        }
        if cfg.range_slow > 0. {
            b.hold_aura_on(i, Watch::ANYONE, move |b| slow(b, i, cfg.range_slow));
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        let a = &b.actors()[i];
        if let Some(cfg) = a.unit_config::<Ascalon>().copied() {
            shadow(b, i, a.tile(), cfg, false);
        }
    });
    h.on_skill_start.on(0, false, |b, i, _| {
        if let Some(cfg) = b.actors()[i].unit_config::<Ascalon>().copied()
            && cfg.range_slow > 0.
        {
            slow(b, i, cfg.range_slow);
        }
    });
    h.on_damage_output.from_kit::<Ascalon>(0, false, |b, j, hit, _| {
        if let Some(i) = hit.source
            && hit.attack_type == AttackType::Normal
            && hit.kind != DamageType::Element
            && b.actors()[j].is_enemy()
            && b.actors()[i].alive
            && !b.actors()[i].hidden
            && let Some(cfg) = b.actors()[i].unit_config::<Ascalon>().copied()
        {
            add_dread(b, i, j, cfg, false);
            mark_heal(b, i, j, cfg);
        }
    });
    h.on_death_context.on(0, false, |b, j, reason, _, _| {
        let foe = b.actors()[j].is_enemy();
        let fall = b.actors()[j].position();
        for i in b.ally_indices().collect::<Vec<_>>() {
            let a = &b.actors()[i];
            let Some(cfg) = a.unit_config::<Ascalon>().copied() else {
                continue;
            };
            let mine = |f: &Buff, key: &str| f.key == key && f.source == Some(i);
            if j == i {
                for k in b.spawned_indices() {
                    for key in [DREAD, HEAL] {
                        if b.in_enemy_list(k) && b.actors()[k].buffs().iter().any(|f| mine(f, key)) {
                            b.actor_mut(k).remove(key);
                        }
                    }
                }
            } else if foe && reason == DeathReason::Killed && a.alive && !a.hidden {
                if cfg.heal > 0. && b.actors()[j].buffs().iter().any(|f| mine(f, HEAL)) {
                    heal_self(b, i, cfg.heal);
                }
                if cfg.radius > 0.
                    && b.actors()[i].active
                    && !b.actors()[j].is_flying()
                    && b.body_in_current_range(i, j)
                {
                    for k in b.centre_foes_in_radius(fall, cfg.radius) {
                        if k != j && !b.actors()[k].is_flying() && b.can_target_with_profile(i, k) {
                            add_dread(b, i, k, cfg, true);
                            mark_heal(b, i, k, cfg);
                        }
                    }
                }
            }
        }
    });
    h.on_dodge.on(0, false, |b, target, event| {
        let unit = &b.actors()[target];
        if let Some(config) = unit.unit_config::<Ascalon>()
            && config.miss_heal > 0.
            && s3_active(unit)
            && event.source.is_some_and(|i| b.actors()[i].is_enemy())
        {
            heal_self(b, target, config.miss_heal);
        }
    });
}
