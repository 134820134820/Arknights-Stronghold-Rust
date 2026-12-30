use simcore_engine::engine::Schedule;
use simcore_engine::engine::{Cadence, First};
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, Flag, Grant, StatusEvent,
};
use simcore_model::math::hypot;

pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const S1: &str = "skchr_phatm2_1";
const S2: &str = "skchr_phatm2_2";
const S3: &str = "skchr_phatm2_3";
const CALL: &str = "token_10054_phatm2_encdool";
const CAGE: &str = "token_10055_phatm2_mndclv";
const DREAM: &str = "phatm2:dream";
const UNMOVE: &str = "phatm2:unmove";
const PULSE: f64 = 0.1; // IV, also the initial delay of both damage-over-time effects.

#[derive(Debug, Clone, Copy)]
struct Call {
    life: f64,
    cap: usize,
    arrive: f64,
    slow: f64,
    duration: f64,
    interval: f64,
    neural: f64,
    arts: f64,
}

impl Call {
    fn read(def: &Value, skill: &Value) -> Self {
        let bb = &def["skill"]["bb"];
        let pick = |key, default| n(bb, key, n(skill, key, default));
        // The token's own skill and lifetime talent take precedence over the caster's skill values.
        let duration = def["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|t| num(&t["bb"]["duration"]));
        Self {
            life: duration.unwrap_or_else(|| pick("interval", 10.)),
            cap: pick("max_target", 4.).floor().max(1.) as usize,
            arrive: pick("ability_range_radius", 0.4),
            slow: pick("sluggish", 6.),
            duration: pick("buff_time", 6.),
            interval: pick("interval_damage", 0.5).max(PULSE),
            neural: pick("ep_damage_ratio_token", 0.),
            arts: pick("atk_scale", 1.),
        }
    }
}

#[derive(Debug, Default)]
struct Lure {
    enemies: Vec<usize>,
    end: f64,
    attack: f64,
}

#[derive(Debug)]
struct Bacchus {
    main: f64,
    splash: f64,
    radius: f64,
    toggle_radius: f64,
    dream_speed: f64,
    dream_fill: f64,
    elite_scale: f64,
    bind: f64,
    bind_scale: f64,
    theatre_fill: f64,
    theatre_interval: f64,
    burst_recovery: f64,
    cage_after: f64,
    call_bb: Value,
}

#[derive(Debug, Default)]
struct Cage {
    until: Option<f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.target_priority = Some(TargetPriority::NotBurst);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            skill.attack.hits = Some(n(bb, "times", 2.).floor().max(1.) as usize);
        }
        S2 => {
            skill.kind = SkillKind::Toggle;
            skill.rule = SkillTrigger::SpFull;
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        S3 => {
            skill.range = grid(&d["skill"]["rangeGrid"]);
            skill.target_priority = Some(TargetPriority::NotBurst);
            attack_bonus(skill, bb);
        }
        _ => return Err(format!("unsupported skill {}", skill.id)),
    }
    let t1 = &d["namedTalents"][0]["bb"];
    let t2 = &d["namedTalents"][1]["bb"];
    let radius = n(t1, "range_radius", 1.3);
    unit.kit_config = Some(std::sync::Arc::new(Bacchus {
        main: n(t1, "attack@ep_damage_ratio", 0.),
        splash: n(t1, "ep_damage_ratio", 0.),
        radius,
        toggle_radius: n(bb, "talent@range_radius", radius),
        dream_speed: n(t2, "attack_speed", 0.).abs(),
        dream_fill: n(t2, "value", 0.),
        elite_scale: n(&d["traitBb"], "ep_damage_scale", 1.),
        bind: n(bb, "unmove", 0.),
        bind_scale: n(bb, "ep_damage_scale", 1.),
        theatre_fill: n(bb, "ep_damage_ratio", 0.),
        theatre_interval: n(bb, "interval", 1.).max(PULSE),
        burst_recovery: n(bb, "talent@ep_break_recover_speed", 0.),
        cage_after: n(bb, "phatm2_s_3[token_cooldown].interval", 30.),
        call_bb: if skill.id == S2 {
            bb.clone()
        } else {
            Value::Null
        },
    }));
    unit.board_token = Some(call_kit);
    Ok(())
}

fn call_kit(owner: &UnitContent, unit: &mut UnitContent, def: &Value) -> Result<bool, String> {
    if unit.id != CALL {
        return Ok(false);
    }
    let kit = owner
        .kit_config
        .as_deref()
        .and_then(|v| v.downcast_ref::<Bacchus>())
        .ok_or("call token missing owner kit")?;
    unit.kit_config = Some(std::sync::Arc::new(Call::read(def, &kit.call_bb)));
    unit.install_owned_hooks = Some(install_call_tick);
    unit.profile.no_attack = true;
    unit.skill = None;
    Ok(true)
}

fn skill_on(b: &Battle, i: usize, id: &str) -> bool {
    let a = &b.actors()[i];
    a.active && a.skill_definition().is_some_and(|s| s.id == id)
}

fn live(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    a.alive && !a.hidden
}

fn neural(
    b: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    tags: &[&'static str],
    gone: bool,
) {
    if amount > 0. {
        let mut hit = DamageEvent::classified(
            (!gone).then_some(source), DamageType::Element, amount,
            DamagePath::NotApplicable,
            AttackType::None,
        );
        hit.attribute_to(Some(source));
        hit.element = Some("neural");
        hit.tags.extend_from_slice(tags);
        b.deal_damage(target, hit);
    }
}

fn splash(b: &mut Battle, i: usize, target: usize, ratio: f64, radius: f64) {
    if ratio <= 0. {
        return;
    }
    let point = b.actors()[target].position();
    for j in b.centre_foes_in_radius(point, radius) {
        if j != target {
            neural(b, i, j, b.actors()[i].attack() * ratio, &["talent"], false);
        }
    }
}

/// While 梦魇 lasts on an enemy she slows its attacks; `hold_dreams` ends it with either.
fn dream(b: &mut Battle, i: usize, target: usize, speed: f64) {
    b.apply_strongest(
        target,
        DREAM,
        f64::INFINITY,
        speed,
        json!({"aspd":-speed}),
        Some(i),
    );
}

fn hold_dreams(b: &mut Battle, i: usize, speed: f64) {
    let on = live(b, i);
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        DREAM,
        i,
        speed,
        |b, j| {
            let a = &b.actors()[j];
            on && a.alive
                && a.is_enemy()
                && !a.hidden
                && a.buffs().iter().any(|f| f.key == "neuralBurst")
        },
        |_, _| json!({"aspd":-speed}),
    );
}

fn call_tick(b: &mut Battle, i: usize, cfg: Call) {
    let Some(lure) = b.actors()[i]
        .content
        .get::<Lure>()
        .filter(|l| live(b, i) && l.enemies.len() < cfg.cap)
    else {
        return;
    };
    let end = lure.end;
    let actor = &b.actors()[i];
    let tile = actor.tile();
    let (x, y) = actor.position();
    let mut candidates = b.range_targets_in_index_order(i, false);
    candidates.retain(|&j| {
        let e = &b.actors()[j];
        !lure.enemies.contains(&j)
            && !e.flag(Flag::Attract)
            && (e.enemy_definition().is_some_and(|d| d.flying)
                || !b.battlefield().field_path(e.tile(), tile).is_empty())
    });
    let distance = |j: usize| hypot(b.actors()[j].x - x, b.actors()[j].y - y);
    candidates.sort_by(|&a, &c| {
        b.actors()[c]
            .elite_or_boss()
            .cmp(&b.actors()[a].elite_or_boss())
            .then_with(|| distance(a).total_cmp(&distance(c)))
            .then(a.cmp(&c))
    });
    for j in candidates {
        if b.actors()[i]
            .content
            .get::<Lure>()
            .is_some_and(|l| l.enemies.len() >= cfg.cap)
        {
            break;
        }
        let mut status = StatusEvent::new(Status::Attract, (end - b.time()).max(0.05));
        status.point = Some(tile);
        if b.apply_status(Some(i), j, status) {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Lure>()
                .enemies
                .push(j);
        }
    }
}

fn attracted_by(b: &Battle, i: usize, j: usize) -> bool {
    let a = &b.actors()[j];
    a.alive && a.has_status_of(Status::Attract, i)
}

#[derive(Debug)]
struct Delirium {
    source: usize,
    config: Call,
    attack: f64,
    next: Schedule,
}

#[derive(Debug, Default)]
struct Deliriums(std::collections::BTreeMap<u64, Delirium>);

fn delirium_tick(b: &mut Battle, target: usize, buff: &Buff) {
    let now = b.time();
    let Some(dot) = b
        .actor_mut(target)
        .content_mut()
        .get_or_default::<Deliriums>()
        .0
        .get_mut(&buff.seq)
    else {
        return;
    };
    if !dot.next.due(now) { return; }
    let (i, cfg, atk) = (dot.source, dot.config, dot.attack);
    let gone = !b.actors()[i].alive;
    // This neural damage is fixed: the target's resistance is divided out before the elemental hit applies
    // it.
    const MIN_INTAKE: f64 = 0.05; // damage never falls below 5%
    let resistance = b.actors()[target]
        .enemy_definition()
        .map_or(0., |e| e.ep_resistance);
    let intake = (1. - (resistance / 100.).clamp(0., 1.)).max(MIN_INTAKE);
    neural(
        b,
        i,
        target,
        atk * cfg.neural / intake,
        &["skill", "phatm2:fixed"],
        gone,
    );
    if b.actors()[target].alive {
        let mut hit = DamageEvent::classified(
            (!gone).then_some(i), DamageType::Arts, atk * cfg.arts,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        hit.tags = vec!["skill", "dot", "phatm2:delirium"];
        hit.attribute_to(Some(i));
        hit.is_skill = true;
        b.deal_damage(target, hit);
    }
}

fn forget_delirium(b: &mut Battle, j: usize, buff: &Buff) {
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<Deliriums>()
        .0
        .remove(&buff.seq);
}

fn call_left(b: &mut Battle, token: usize, cfg: Call, owner: usize) {
    let Some(lure) = b
        .actor_mut(token)
        .content_mut()
        .get_mut::<Lure>()
        .map(std::mem::take)
    else {
        return;
    };
    for j in lure.enemies {
        if attracted_by(b, token, j) {
            b.end_status(j, Status::Attract, token);
        }
    }
    let key = format!("phatm2:delirium#{}", owner + 1);
    let next = Cadence::new(cfg.interval, First::After(PULSE)).starting(b.time());
    for j in b.range_targets_in_index_order(token, false) {
        if cfg.slow > 0. {
            b.status(owner, j, Status::Sluggish, cfg.slow);
        }
        let mut buff = Buff::new(&key, Value::Null);
        buff.source = Some(owner);
        buff.left = cfg.duration;
        buff.ticker = Some(Cadence::each_frame().ticker(0., delirium_tick));
        buff.on_expire = Some(forget_delirium);
        let seq = b.actors()[j].assign_buff_seq(&mut buff);
        let dots = &mut b.actor_mut(j).content_mut().get_or_default::<Deliriums>().0;
        dots.retain(|_, d| d.source != owner);
        dots.insert(
            seq,
            Delirium {
                source: owner,
                config: cfg,
                attack: lure.attack,
                next,
            },
        );
        b.actor_mut(j).put(buff);
    }
}

fn tokens(b: &Battle, i: usize, key: &str) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, t)| t.alive && t.key() == key && t.summon_owner() == Some(i))
        .map(|(j, _)| j)
        .collect()
}

fn withdraw_calls(b: &mut Battle, i: usize) {
    b.clear_skill_summon_stock(i, CALL);
    for j in tokens(b, i, CALL) {
        b.withdraw_token(j);
    }
}

fn cage_at(b: &mut Battle, i: usize, j: usize, refresh: bool, after: f64) {
    let p = b.actors()[j].tile();
    if !b.battlefield().inside(p) {
        return;
    }
    let existing = b
        .actors()
        .iter()
        .position(|a| a.alive && a.key() == CAGE && a.tile() == p);
    if let Some(cage) = existing {
        if refresh {
            cage_block(b, cage);
        }
        return;
    }
    if !b.battlefield().low(p) {
        return;
    }
    let Some(cage) = b.spawn_kit_token(i, CAGE, p, |u, _| {
        u.profile.no_attack = true;
        u.install_owned_hooks = Some(install_cage_tick);
        u.initial_token_flags.after.push((
            "trait:cage",
            json!({"isolated":true,"noHeal":true,"camou":true,"noNewBlock":true}),
        ));
    }) else {
        return;
    };
    let until = (!skill_on(b, i, S3)).then(|| b.time() + after);
    b.actor_mut(cage).content_mut().insert(Cage { until });
    cage_block(b, cage);
}

fn cage_block(b: &mut Battle, i: usize) {
    if b.block_enemies_on_summon_tile(i) {
        let weight: f64 = b.actors()[i]
            .blocked_enemies()
            .iter()
            .filter_map(|&j| b.actors()[j].enemy_definition())
            .fold(0., |total, e| total + e.block_cnt);
        let mut buff = Buff::new("cage:block", json!({"blockCnt":weight}));
        buff.persist = true;
        b.actor_mut(i).put(buff);
        b.actor_mut(i).set_full();
    }
}

const TRIGGER: &str = "phatm2:trigger";

fn theatre_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let Some(i) = buff.source else { return };
    let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
        return;
    };
    if !b.actors()[j].flag(Flag::BurstLock) {
        let amount = c.theatre_fill * b.actors()[i].attack();
        neural(b, i, j, amount, &["skill", "dot", "phatm2:theatre"], false);
    }
    if b.actors()[j].flag(Flag::BurstLock) {
        b.withdraw_strongest(j, TRIGGER, i);
    }
}

fn install_call_tick(b: &mut Battle, unit: usize) {
    b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        if let Some(cfg) = a.unit_config::<Call>()
            && live(b, i)
            && b.actors().iter().any(|enemy| {
                enemy.is_enemy() && enemy.alive && enemy.flag(Flag::Attract)
                    && hypot(a.x - enemy.x, a.y - enemy.y) <= cfg.arrive + 1e-9
                    && b.actors().iter().enumerate().any(|(k, token)| {
                        token.alive && token.unit_config::<Call>().is_some()
                            && enemy.has_status_of(Status::Attract, k)
                    })
            })
        {
            b.withdraw_token(i);
        }
    });
}

fn install_cage_tick(b: &mut Battle, unit: usize) {
    b.hooks_mut().on_block_stand.on_owned(unit, 0, false, |b, i, j, to| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let (x, y) = b.actors()[i].position();
        let (ex, ey) = b.actors()[j].position();
        let distance = (ex - x).hypot(ey - y);
        *to = if distance <= 0.2 {
            (ex, ey)
        } else {
            let factor = b.rng_draw() * 0.2 / distance;
            (x + (ex - x) * factor, y + (ey - y) * factor)
        };
    });
    b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, now| {
        let i = b.hook_owner().unwrap();
        let actor = &b.actors()[i];
        if live(b, i)
            && actor.content.get::<Cage>().is_some_and(|cage| {
                !actor.is_blocking() || cage.until.is_some_and(|t| now + 1e-9 >= t)
            })
        {
            b.withdraw_token(i);
        }
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Bacchus>() {
            let speed = c.dream_speed;
            let fill = c.dream_fill;
            let recovery = c.burst_recovery;
            b.hold_aura_on(i, Watch::ANYONE, move |b| {
                let inside = |b: &Battle, j: usize| {
                    let a = &b.actors()[j];
                    live(b, i) && a.is_enemy() && a.alive && !a.hidden && b.body_in_current_range(i, j)
                };
                let all = 0..b.actors().len();
                b.lease_strongest(all.clone(), "phatm2:fill", i, fill, inside, |_, _| Value::Null);
                if recovery > 0. {
                    b.lease_strongest(all, "phatm2:recovery", i, recovery,
                        |b, j| skill_on(b, i, S3) && inside(b, j), |_, _| Value::Null);
                }
            });
            if speed > 0. {
                b.hold_aura_on(i, Watch::ANYONE, move |b| hold_dreams(b, i, speed));
            }
        }
        if let Some(cfg) = b.actors()[i].unit_config::<Call>().copied() {
            b.schedule_periodic(Cadence::delayed(PULSE), Some(i), move |b| {
                call_tick(b, i, cfg);
                true
            });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(cfg) = b.actors()[i].unit_config::<Call>().copied()
            && let Some(owner) = b.actors()[i].summon_owner()
        {
            let lure = Lure {
                enemies: Vec::new(),
                end: b.time() + cfg.life,
                attack: b.actors()[owner].attack(),
            };
            b.actor_mut(i).content_mut().insert(lure);
            b.start_token_countdown(i, cfg.life);
        }
    });
    h.on_death.on(10, false, |b, i| {
        if let Some(cfg) = b.actors()[i].unit_config::<Call>().copied()
            && let Some(owner) = b.actors()[i].summon_owner()
        {
            call_left(b, i, cfg, owner);
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if b.actors()[i].unit_config::<Call>().is_some() {
            b.dock_skill_token(i);
        }
    });
    h.on_death.on(-20, false, |b, i| {
        if b.actors()[i].unit_config::<Call>().is_some()
            && let Some(owner) = b.actors()[i].summon_owner()
            && live(b, owner)
            && skill_on(b, owner, S2)
        {
            b.release_skill_summon(owner, CALL, 1);
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Bacchus>().is_some() {
            withdraw_calls(b, i);
            for j in tokens(b, i, CAGE) {
                b.withdraw_token(j);
            }
        }
    });

    h.on_damage_hit.from_kit::<Bacchus>(-1000, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
            return;
        };
        if d.cancel
            || !d.is_attack()
            || d.off_target
            || !b.actors()[j].is_enemy()
            || b.actors()[j].hp() <= 0.
        {
            return;
        }
        let (main, splash_ratio) = (c.main, c.splash);
        let radius = if skill_on(b, i, S2) {
            c.toggle_radius
        } else {
            c.radius
        };
        neural(b, i, j, b.actors()[i].attack() * main, &["talent"], false);
        splash(b, i, j, splash_ratio, radius);
    });
    h.on_enemy_attack_start.on(0, false, |b, j, _| {
        if let Some(i) = b.actors()[j].buff("phatm2:fill").and_then(|f| f.source)
            && let Some(c) = b.actors()[i].unit_config::<Bacchus>()
            && b.actors()[j].hp() > 0.
        {
            neural(b, i, j, c.dream_fill, &["talent"], false);
        }
    });
    h.on_element_hit.on(0, false, |b, j, d| {
        if let Some(i) = d.source
            && let Some(c) = b.actors()[i].unit_config::<Bacchus>()
            && c.elite_scale > 1.
            && b.actors()[j].elite_or_boss()
        {
            d.multiplier *= c.elite_scale;
        }
        if d.element == Some("neural")
            && let Some(f) = b.actors()[j].buffs().iter().find(|f| f.key == UNMOVE)
            && let Some(i) = f.source
            && let Some(c) = b.actors()[i].unit_config::<Bacchus>()
            && c.bind_scale > 1.
        {
            d.multiplier *= c.bind_scale;
        }
    });
    h.on_element_burst.on(0, false, |b, _, _, j, element| {
        if element != "neural" || !b.actors()[j].is_enemy() {
            return;
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
                continue;
            };
            if live(b, i) && b.actors()[j].alive && c.dream_speed > 0. {
                dream(b, i, j, c.dream_speed);
            }
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
                continue;
            };
            if live(b, i)
                && b.actors()[j].alive
                && skill_on(b, i, S3)
                && b.body_in_current_range(i, j)
            {
                cage_at(b, i, j, true, c.cage_after);
            }
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, j, hit| {
        if !hit.is_skill() || !b.actors()[i].skill_definition().is_some_and(|s| s.id == S1) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
            return;
        };
        let (span, scale) = (c.bind, c.bind_scale);
        if b.status(i, j, Status::Bind, span) {
            let dur = b.actors()[j]
                .buffs()
                .iter()
                .find(|f| f.key == "bind")
                .map_or(span, |f| f.left);
            b.apply_strongest(j, UNMOVE, dur, Grant::unranked(scale), json!({}), Some(i));
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
            return;
        };
        match skill.id.as_str() {
            S2 => {
                b.release_skill_summon(i, CALL, 1);
            }
            S3 => {
                let (ratio, radius, after) = (c.splash, c.radius, c.cage_after);
                for j in tokens(b, i, CAGE) {
                    b.actor_mut(j).content_mut().get_or_default::<Cage>().until = None;
                }
                for j in 0..b.actors().len() {
                    let a = &b.actors()[j];
                    if !a.is_enemy()
                        || !a.alive
                        || a.hidden
                        || !a.flag(Flag::BurstLock)
                        || !b.body_in_current_range(i, j)
                    {
                        continue;
                    }
                    splash(b, i, j, ratio, radius);
                    if b.actors()[j].alive
                        && b.actors()[j].buffs().iter().any(|f| f.key == "neuralBurst")
                    {
                        cage_at(b, i, j, false, after);
                    }
                }
            }
            _ => {}
        }
    });
    h.on_skill_tick.on_kit::<Bacchus>(|b, i, skill| {
        let dt = b.dt();
        if skill.id != S3 {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
            return;
        };
        let shorten = dt * c.burst_recovery;
        if shorten <= 0. {
            return;
        }
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if a.alive
                && a.is_enemy()
                && !a.hidden
                && a.buff("phatm2:recovery").is_some_and(|f| f.source == Some(i))
                && let Some(mut f) = a
                    .buffs()
                    .iter()
                    .find(|f| f.key == "neuralBurst" && f.left.is_finite())
                    .cloned()
            {
                f.left -= shorten;
                b.actor_mut(j).put(f);
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Bacchus>() else {
            return;
        };
        if b.actors()[i].skill_definition().is_some_and(|s| s.id == S2) {
            withdraw_calls(b, i);
        } else if b.actors()[i].skill_definition().is_some_and(|s| s.id == S3) {
            let until = b.time() + c.cage_after;
            for j in 0..b.actors().len() {
                if b.in_enemy_list(j) {
                    b.withdraw_strongest(j, TRIGGER, i);
                }
            }
            for j in tokens(b, i, CAGE) {
                b.actor_mut(j).content_mut().get_or_default::<Cage>().until = Some(until);
            }
        }
    });
    h.on_damage_taken.from_actor(|b, i| b.actors()[i].skill_definition().is_some_and(|k| k.id == S3), 0, false, |b, j, d, amount| {
        let Some(i) = d.source else { return };
        let a = &b.actors()[j];
        if amount <= 0.
            || d.kind != DamageType::Element
            || d.element != Some("neural")
            || !a.is_enemy()
            || !a.alive
            || a.flag(Flag::BurstLock)
            || !skill_on(b, i, S3)
        {
            return;
        }
        if a.buff(TRIGGER).is_some_and(|f| f.grants_from(i)) {
            return;
        }
        let c = b.actors()[i].unit_config::<Bacchus>().unwrap();
        let (fill, interval) = (c.theatre_fill, c.theatre_interval);
        let clock = Cadence::new(interval, First::After(PULSE)).ticker(0., theatre_tick);
        b.apply_strongest_ticking(j, TRIGGER, f64::INFINITY, fill, Value::Null, Some(i), Some(clock));
    });
    h.on_damage_hit.on(1000, false, |b, j, d| {
        if b.actors()[j].content.get::<Cage>().is_some()
            && !d
                .source
                .is_some_and(|i| b.actors()[j].blocked_enemies().contains(&i))
        {
            d.cancel = true;
        }
    });
    h.on_hp_damage.on(0, false, |b, j, _, d| {
        if b.actors()[j].content.get::<Cage>().is_some() {
            d.amount = d.amount.min(1.);
        }
    });
}
