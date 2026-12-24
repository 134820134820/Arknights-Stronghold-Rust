use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackPath, AttackType, Battle, Buff, BuffTicker, DamageCancellation, DamageEvent,
    DeathReason, HealOptions,
};

const S1: &str = "skchr_ascln_1";
const S2: &str = "skchr_ascln_2";
const S3: &str = "skchr_ascln_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const DREAD: &str = "ascln:dread";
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
    for talent in &mut u.talents {
        if let Talent::Permanent { key, mods } = talent
            && key == "trait:stalker"
        {
            // Her taunt is already part of her stats.
            mods.retain(|(attr, _)| attr != "taunt");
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
        let mut hit = DamageEvent::new(
            Some(i),
            DamageType::Arts,
            src.attack() * cfg.ratio * ticker.data,
        );
        hit.attack_type = AttackType::Buff;
        hit.path = Some(AttackPath::Melee);
        hit.can_dodge = false;
        hit.tags = vec!["talent", "dot", DREAD];
        b.deal_damage(j, hit);
    }
}

/// One stack of layers for every 阿斯卡纶: all of them add layers to the first one's, which keeps her attack, ratio
/// and slow and leaves with her.
fn add_dread(b: &mut Battle, i: usize, j: usize, cfg: Ascalon) {
    let target = &b.actors()[j];
    if !target.alive || target.hp() <= 0. || cfg.duration <= 0. {
        return;
    }
    let old = target.buffs().iter().find(|f| f.key == DREAD);
    let owner = old.and_then(|f| f.source).unwrap_or(i);
    let cfg = b.actors()[owner].unit_config::<Ascalon>().copied().unwrap_or(cfg);
    let mut clock = old.and_then(|buff| buff.ticker).unwrap_or(BuffTicker {
        interval: cfg.interval,
        acc: 0.,
        data: 0.,
        tick: dread_tick,
    });
    clock.data = (clock.data + 1.).min(cfg.cap);
    let mut buff = Buff::new(
        DREAD,
        json!({"moveMul": (1. - cfg.slow * clock.data).max(0.)}),
    );
    if let Some(old) = old {
        // Keep the tick clock and attachment order when a hit refreshes the debuff.
        buff.seq = old.seq;
    }
    buff.ticker = Some(clock);
    buff.source = Some(owner);
    buff.left = cfg.duration;
    b.actor_mut(j).put(buff);
}

fn slow(b: &mut Battle, i: usize, value: f64) {
    let on = b.actors()[i].alive && !b.actors()[i].hidden && b.actors()[i].active;
    let foes = if on { b.range_targets_in_index_order(i, false) } else { Vec::new() };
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

#[derive(Debug)]
struct MissRoll {
    id: u32,
    miss: bool,
}

#[derive(Debug, Default)]
struct MissOwners(Vec<usize>);

// One miss roll for a whole volley, after the priority-300 cuts.
fn miss_hit(battle: &mut Battle, target: usize, event: &mut DamageEvent) {
    let Some(MissOwners(owners)) = battle.content().get::<MissOwners>() else {
        return;
    };
    let Some(enemy) = event.source else { return };
    let source = &battle.actors()[enemy];
    if !source.is_enemy()
        || source.is_flying()
        || !event.is_attack
        || event.cancel
        || !matches!(event.kind, DamageType::Phys | DamageType::Arts)
    {
        return;
    }
    let last = event.source_attack.and_then(|id| {
        source
            .content()
            .get::<MissRoll>()
            .filter(|roll| roll.id == id)
    });
    let (miss, first) = if let Some(roll) = last {
        (roll.miss, false)
    } else {
        let mut cut: f64 = 0.;
        for &i in owners {
            let unit = &battle.actors()[i];
            if let Some(config) = unit.unit_config::<Ascalon>()
                && s3_active(unit)
                && battle.body_in_current_range(i, enemy)
            {
                cut = cut.max(if event.kind == DamageType::Arts {
                    config.miss_arts
                } else {
                    config.miss_phys
                });
            }
        }
        let miss = cut > 0. && battle.rng_draw() < cut.min(1.);
        if let Some(id) = event.source_attack {
            battle
                .actor_mut(enemy)
                .content_mut()
                .insert(MissRoll { id, miss });
        }
        (miss, true)
    };
    if !miss {
        return;
    }
    if event.cancel_for(DamageCancellation::Miss) {
        battle.stop_propagation();
    }
    let unit = &battle.actors()[target];
    if first
        && s3_active(unit)
        && let Some(config) = unit.unit_config::<Ascalon>()
        && config.miss_heal > 0.
    {
        heal_self(battle, target, config.miss_heal);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, false, |b| {
        for i in 0..b.operator_count() {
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
            b.content_mut().get_or_default::<MissOwners>().0.push(i);
        }
        if cfg.module_slow < 0. {
            let key = format!("ascln:ambx#{}", i + 1);
            b.hold_aura_on(i, Watch::ANYONE, move |b| {
                let on = b.actors()[i].alive && !b.actors()[i].hidden;
                let foes = if on { b.range_targets_in_index_order(i, false) } else { Vec::new() };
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
    h.on_damage_taken.on(0, false, |b, j, hit, _| {
        if let Some(i) = hit.source
            && hit.is_attack
            && hit.kind != DamageType::Element
            && b.actors()[j].is_enemy()
            && b.actors()[i].alive
            && !b.actors()[i].hidden
            && let Some(cfg) = b.actors()[i].unit_config::<Ascalon>().copied()
        {
            add_dread(b, i, j, cfg);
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
            let mine = |f: &Buff| f.key == DREAD && f.source == Some(i);
            if j == i {
                // Only enemies still in the enemy list; a fallen one already dropped from it keeps its debuff.
                for k in b.operator_count()..b.actors().len() {
                    if b.in_enemy_list(k) && b.actors()[k].buffs().iter().any(mine) {
                        b.actor_mut(k).remove(DREAD);
                    }
                }
            } else if foe && reason == DeathReason::Killed && a.alive && !a.hidden {
                if cfg.heal > 0. && b.actors()[j].buffs().iter().any(mine) {
                    heal_self(b, i, cfg.heal);
                }
                if cfg.radius > 0.
                    && b.actors()[i].active
                    && !b.actors()[j].is_flying()
                    && b.body_in_current_range(i, j)
                {
                    for k in b.centre_foes_in_radius(fall, cfg.radius) {
                        if k != j && !b.actors()[k].is_flying() && b.can_target_with_profile(i, k) {
                            add_dread(b, i, k, cfg);
                        }
                    }
                }
            }
        }
    });
    h.on_damage_hit.on(290, false, miss_hit); // after the priority-300 cuts
    // The S3 dodge heal triggers only on damage from an enemy.
    h.on_dodge.on(0, false, |b, target, event, _| {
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
