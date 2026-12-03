use super::{
    tier5::{AURA_DUR, AURA_IV, in_faction},
    *,
};
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Battle, Buff, BuffTicker, DT, DamageEvent, Flag, StatusEvent, stage::COLS,
};
use simcore_model::math::hypot;
use std::rc::Rc;

const S1: &str = "skchr_titi_1";
const S2: &str = "skchr_titi_2";
const S3: &str = "skchr_titi_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const WARD: &str = "titi:ward";
const ALLY_SLEEP: &str = "titi:allySleep";
const RING1: f64 = 1.5; // kits/shared/tier5.js RING1 ("周围").

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    S1,
    S2,
    S3,
}

#[derive(Clone, Copy, Debug)]
struct Titi {
    mode: Mode,
    hit_sleep: f64,
    chance: f64,
    talent_scale: f64,
    min_scale: f64,
    max_scale: f64,
    chain_sleep: f64,
    radius: f64,
    chain_count: usize,
    still_scale: f64,
    dream_scale: f64,
    vigor_threshold: f64,
    vigor_aspd: f64,
}

/// S2 `unit.mem.titiWard` / `titiWardAcc`: the warded units with their ward instance, and the pulse clock.
#[derive(Debug, Default)]
struct Ward {
    targets: Vec<(usize, u64)>,
    acc: f64,
}

/// S3 `asleep` Map (kit install closure, kept across redeployments): enemy → time it fell asleep. Entries carry an
/// insertion number so that the tick walk follows JS Map iteration while entries are deleted and added.
#[derive(Debug, Default)]
struct Asleep {
    next: u64,
    entries: Vec<(u64, usize, f64)>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["talents"][0]["bb"];
    let t1 = &d["talents"][1]["bb"];
    let mode = match s.id.as_str() {
        S1 => Mode::S1,
        S2 => Mode::S2,
        _ => Mode::S3,
    };
    // trait { hitSleep: true }: she targets and damages sleeping enemies.
    u.profile.hit_sleep = true;
    attack_bonus(s, bb);
    s.attack.enabled = true;
    let hit_sleep = match mode {
        Mode::S3 => n(bb, "attack@sleep", n(bb, "sleep", 5.)),
        _ => n(bb, "attack@sleep", 0.),
    };
    match mode {
        Mode::S1 => {}
        // skchr_titi_2: attack { noAttack: true }
        Mode::S2 => s.attack.no_attack = true,
        // skchr_titi_3 (.skill): attack.maxTargets
        Mode::S3 => s.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize),
    }
    u.install_owned_hooks = Some(install_titi);
    u.kit_config = Some(Rc::new(Titi {
        mode,
        hit_sleep,
        chance: n(bb, "attack@prob", 0.),
        talent_scale: n(bb, "talent_scale", 1.),
        min_scale: n(bb, "min_atk_scale", 1.),
        max_scale: n(bb, "max_atk_scale", n(bb, "min_atk_scale", 1.)),
        chain_sleep: n(bb, "sleep", hit_sleep),
        radius: n(bb, "range_radius", 1.5),
        chain_count: n(bb, "max_target", 1.).max(1.) as usize,
        still_scale: n(t0, "extra_atk_scale", 0.),
        dream_scale: n(t0, "damage_atk_scale", 0.),
        vigor_threshold: n(t1, "hp_ratio", 0.5),
        vigor_aspd: n(t1, "attack_speed", 0.),
    }));
    Ok(())
}

fn config(b: &Battle, i: usize) -> Titi {
    *b.actors()[i].unit_config::<Titi>().unwrap()
}

/// tier5.js `on`: the holder is on the field.
fn on(a: &Actor) -> bool {
    a.is_alive() && !a.is_hidden()
}

/// S2 封护 "第一天赋效果提升至N倍" while it runs.
fn talent_scale(a: &Actor, c: Titi) -> f64 {
    if c.mode == Mode::S2 && a.active {
        c.talent_scale
    } else {
        1.
    }
}

/// `(b.status ?? b.key) === 'sleep'`: the catalogue sleep and this kit's two sleep buffs.
fn holds_sleep(a: &Actor) -> bool {
    a.buffs.iter().any(|b| b.status_key() == "sleep")
}

fn still(a: &Actor) -> bool {
    a.blocker.is_some()
        || !a.is_moving()
        || a.flag(Flag::Stun)
        || a.flag(Flag::NoMove)
        || a.movement_speed() <= 0.
}

fn talent_damage(b: &mut Battle, i: usize, j: usize, amount: f64, tag: &'static str) {
    let mut damage = DamageEvent::new(Some(i), DamageType::Arts, amount);
    damage.tags = vec!["talent", tag];
    b.deal_damage(j, damage);
}

fn dream(b: &mut Battle, i: usize, c: Titi) {
    let a = &b.actors()[i];
    let amount = a.attack() * c.dream_scale * talent_scale(a, c);
    for j in b.operator_count().. {
        let Some(e) = b.actors().get(j) else { break };
        // titi_t_1: the enemy_sleeping buff only on a unit of type ENEMY (IfTarget BUFF_OWNER, ENEMY)
        if e.is_field_enemy() && e.is_alive() && !e.is_hidden() && e.flag(Flag::Sleep) {
            talent_damage(b, i, j, amount, "titiDream");
        }
    }
}

fn vigor(b: &mut Battle, c: Titi) {
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        // battle.allies(): alive and deployed, a hidden one too
        if a.is_operator()
            && a.is_alive()
            && a.hp_ratio() > c.vigor_threshold
            && in_faction(a, "sargonShip", &["sargon", "minos"])
        {
            let mut buff = Buff::new("titi:vigor", json!({"aspd": c.vigor_aspd}));
            buff.left = AURA_DUR;
            b.actor_mut(j).put(buff);
        }
    }
}

// skchr_titi_2 ward(): 沉睡 until the skill ends; a status-'sleep' buff that other content observes as a sleep entry.
fn ward(b: &mut Battle, i: usize, a: usize) -> u64 {
    let entered = !holds_sleep(&b.actors()[a]);
    let mut buff = Buff::new_status_as(WARD, "sleep", Value::Null);
    buff.flags = json!({"sleep": true});
    b.actor_mut(a).put(buff);
    let seq = b.actors()[a]
        .buffs
        .iter()
        .find(|x| x.key == WARD)
        .map_or(0, |x| x.seq);
    b.release_held(a);
    let event = StatusEvent::new(Status::Sleep, f64::INFINITY);
    b.notify_status_applied(Some(i), a, &event, entered);
    seq
}

// skchr_titi_2 onStart: 生命比例最低, then the latest deployed, then creation order; judged once at the cast.
fn start_ward(b: &mut Battle, i: usize) {
    let mut allies: Vec<usize> = b
        .allies_in_grid(i)
        .into_iter()
        .filter(|&j| j != i && b.actors()[j].is_operator() && b.actors()[j].current_hp() > 0.)
        .collect();
    allies.sort_by(|&j, &k| {
        let (x, y) = (&b.actors()[j], &b.actors()[k]);
        x.hp_ratio()
            .partial_cmp(&y.hp_ratio())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(y.deployment().cmp(&x.deployment()))
            .then(j.cmp(&k))
    });
    let wards: Vec<usize> = std::iter::once(i).chain(allies.first().copied()).collect();
    let targets = wards.into_iter().map(|a| (a, ward(b, i, a))).collect();
    b.actor_mut(i).content_mut().insert(Ward {
        targets,
        acc: AURA_IV,
    });
}

// skchr_titi_2 onTick: every AURA_IV the enemies around a ward sleep AURA_DUR; each pulse is a new entry (`reenter`)
// once per enemy and pulse, unless a longer sleep from elsewhere holds it.
fn pulse_ward(b: &mut Battle, i: usize) {
    let Some(state) = b.actor_mut(i).content_mut().get_mut::<Ward>() else {
        return;
    };
    state.acc += DT;
    if state.acc < AURA_IV - 1e-9 {
        return;
    }
    state.acc = 0.;
    let targets = state.targets.clone();
    let mut pulsed = Vec::new();
    for (a, _) in targets {
        let ward = &b.actors()[a];
        if !ward.is_alive() || !ward.buffs.iter().any(|x| x.key == WARD) {
            continue;
        }
        for e in b.foes_in_radius(ward.position(), RING1) {
            let enemy = &b.actors()[e];
            if !enemy.is_alive() {
                continue;
            }
            let reenter = !pulsed.contains(&e)
                && !enemy
                    .buffs
                    .iter()
                    .any(|x| x.status_key() == "sleep" && x.left > AURA_DUR + 1e-9);
            pulsed.push(e);
            let mut event = StatusEvent::new(Status::Sleep, AURA_DUR);
            event.reenter = reenter;
            b.apply_status(Some(i), e, event);
        }
    }
}

// skchr_titi_2 onEnd: lift the wards this cast placed.
fn end_ward(b: &mut Battle, i: usize) {
    let Some(state) = b.actor_mut(i).content_mut().get_mut::<Ward>() else {
        return;
    };
    for (a, seq) in std::mem::take(&mut state.targets) {
        let first = b.actors()[a].buffs.iter().find(|x| x.key == WARD);
        if first.is_some_and(|x| x.seq == seq) {
            b.actor_mut(a).remove_by_seq(seq);
        }
    }
}

// skchr_titi_3 onEnd: lift the 小睡 of every ally this unit saved. The owner rides in the ticker data (`data.src`).
fn end_ally_sleep(b: &mut Battle, i: usize) {
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if a.is_enemy() {
            continue;
        }
        if let Some(seq) = a
            .buffs
            .iter()
            .find(|x| x.key == ALLY_SLEEP)
            .filter(|x| sleep_source(x) == Some(i))
            .map(|x| x.seq)
        {
            b.actor_mut(j).remove_by_seq(seq);
        }
    }
}

fn sleep_source(buff: &Buff) -> Option<usize> {
    buff.ticker.map(|t| t.data as usize)
}

// `interval: 0.2` onTick: the 小睡 ends once healed to full.
fn ally_sleep_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let a = &b.actors()[j];
    if a.current_hp() >= a.max_hp() - 1e-6 {
        b.actor_mut(j).remove_by_seq(buff.seq);
    }
}

// S3 sleepOthers: "向1.5半径内除该单位外仇恨值最高的敌方单位施加沉睡" — highest taunt, then the nearest, then spawn order.
fn sleep_others(b: &mut Battle, i: usize, from: usize, c: Titi) {
    let (x, y) = b.actors()[from].position();
    let distance = |a: &Actor| hypot(a.x - x, a.y - y);
    let mut candidates: Vec<usize> = b
        .foes_in_radius((x, y), c.radius)
        .into_iter()
        .filter(|&o| {
            o != from && !b.actors()[o].flag(Flag::Sleep) && !super::entlechia::is_candle(b, o)
        })
        .collect();
    candidates.sort_by(|&p, &q| {
        let (pa, qa) = (&b.actors()[p], &b.actors()[q]);
        qa.s.taunt
            .partial_cmp(&pa.s.taunt)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                distance(pa)
                    .partial_cmp(&distance(qa))
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(p.cmp(&q))
    });
    let mut slept = 0;
    for o in candidates {
        if slept >= c.chain_count {
            break;
        }
        if b.status(i, o, Status::Sleep, c.chain_sleep) {
            slept += 1;
        }
    }
}

fn forget(b: &mut Battle, i: usize, id: u64) {
    if let Some(state) = b.actor_mut(i).content_mut().get_mut::<Asleep>() {
        state.entries.retain(|e| e.0 != id);
    }
}

// S3 tick: an enemy that woke takes arts damage growing with its sleep time, then puts another to sleep.
fn wake(b: &mut Battle, i: usize) {
    let mut last = None;
    loop {
        let next = b.actors()[i].content().get::<Asleep>().and_then(|state| {
            state
                .entries
                .iter()
                .find(|e| last.is_none_or(|l| e.0 > l))
                .copied()
        });
        let Some((id, e, since)) = next else { break };
        last = Some(id);
        let enemy = &b.actors()[e];
        if !enemy.is_alive() {
            forget(b, i, id);
            continue;
        }
        if enemy.flag(Flag::Sleep) {
            continue;
        }
        forget(b, i, id);
        let a = &b.actors()[i];
        if !a.active || !on(a) {
            continue;
        }
        let c = config(b, i);
        let scale = c.min_scale
            + (c.max_scale - c.min_scale) * ((b.time() - since) / c.chain_sleep.max(0.1)).min(1.);
        let mut damage = DamageEvent::new(Some(i), DamageType::Arts, a.attack() * scale);
        damage.is_skill = true;
        damage.tags = vec!["skill", "titiWake"];
        b.deal_damage(e, damage);
        sleep_others(b, i, e, c);
    }
}

fn install_titi(b: &mut Battle, i: usize) {
    let c = config(b, i);
    b.hooks_mut()
        .on_damage_taken
        .on_owned(i, 0, false, |b, j, damage, _| {
            let i = b.hook_owner().unwrap();
            if damage.source != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let e = &b.actors()[j];
            if damage.is_attack
                && damage.attack_type != AttackType::Splash
                && damage.kind != DamageType::Element
                && e.is_enemy()
                && e.is_alive()
                && still(e)
            {
                let c = *a.unit_config::<Titi>().unwrap();
                let amount = a.attack() * c.still_scale * talent_scale(a, c);
                talent_damage(b, i, j, amount, "titiStill");
            }
        });
    b.every_owned_effect(i, 1., false, move |b| {
        if b.actors()[i].is_alive() && !b.actors()[i].is_hidden() {
            dream(b, i, c);
        }
        true
    });
    b.every_owned_effect(i, AURA_IV, false, move |b| {
        if b.actors()[i].is_alive() && !b.actors()[i].is_hidden() {
            vigor(b, c);
        }
        true
    });
    match c.mode {
        Mode::S1 => {}
        Mode::S2 => install_ward(b, i),
        Mode::S3 => {
            install_ally_sleep_cleanup(b, i);
            install_bloom(b, i);
        }
    }
}

fn install_ward(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            start_ward(b, i);
        }
    });
    h.on_skill_tick.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            pulse_ward(b, i);
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            end_ward(b, i);
        }
    });
}

fn install_ally_sleep_cleanup(b: &mut Battle, i: usize) {
    b.hooks_mut()
        .on_before_skill_cleanup
        .on_owned(i, 0, false, |b, i| {
            if b.hook_owner() == Some(i) {
                end_ally_sleep(b, i);
            }
        });
}

// The kit install of skchr_titi_3, in its listener order: statusApplied, tick, kill, fatal (priority 5).
fn install_bloom(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    // sleep applied by anyone counts
    h.on_status_applied
        .on_owned(i, 0, false, |b, _, target, event, _| {
            let i = b.hook_owner().unwrap();
            if event.status != Status::Sleep || !b.actors()[target].is_enemy() {
                return;
            }
            let now = b.time();
            let state = b.actor_mut(i).content_mut().get_or_default::<Asleep>();
            if !state.entries.iter().any(|e| e.1 == target) {
                state.entries.push((state.next, target, now));
                state.next += 1;
            }
        });
    h.on_tick.on_owned(i, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        if b.actors()[i]
            .content()
            .get::<Asleep>()
            .is_some_and(|s| !s.entries.is_empty())
        {
            wake(b, i);
        }
    });
    // knocked out asleep: no damage, the chain sleep only
    h.on_kill_victim.on_owned(i, 0, false, |b, _, victim| {
        let i = b.hook_owner().unwrap();
        if !b.actors()[victim].is_enemy() {
            return;
        }
        let Some(state) = b.actor_mut(i).content_mut().get_mut::<Asleep>() else {
            return;
        };
        let Some(at) = state.entries.iter().position(|e| e.1 == victim) else {
            return;
        };
        state.entries.remove(at);
        let a = &b.actors()[i];
        if a.active && on(a) {
            let c = config(b, i);
            sleep_others(b, i, victim, c);
        }
    });
    // other allies in range fall asleep instead of dying, until healed to full or the skill ends
    h.on_fatal.on_owned(i, 5, false, |b, j, _, _, prevented| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[j];
        if *prevented || a.is_enemy() || j == i {
            return;
        }
        if let Some(guard) = a.buffs.iter().find(|x| x.key == ALLY_SLEEP) {
            if sleep_source(guard) == Some(i) {
                *prevented = true;
            }
            return;
        }
        let unit = &b.actors()[i];
        let (r, col) = a.tile();
        let in_range = u16::try_from(r * COLS + col).is_ok_and(|k| unit.range_keys().contains(&k));
        if !a.is_operator() || !unit.active || !on(unit) || !in_range {
            return;
        }
        *prevented = true;
        let entered = !holds_sleep(a);
        let mut buff = Buff::new_status_as(ALLY_SLEEP, "sleep", Value::Null);
        buff.flags = json!({"sleep": true});
        buff.ticker = Some(BuffTicker {
            interval: 0.2,
            acc: 0.,
            data: i as f64,
            tick: ally_sleep_tick,
        });
        b.actor_mut(j).put(buff);
        let event = StatusEvent::new(Status::Sleep, f64::INFINITY);
        b.notify_status_applied(Some(i), j, &event, entered);
    });
}

// The skill attack's onHit: S1 rolls attack@prob, S3 always sleeps a target that is not asleep.
pub(super) fn install(h: &mut Hooks) {
    h.on_attack_hit.on(0, false, |b, i, j, impact| {
        let e = &b.actors()[j];
        if !impact.is_skill() || !e.is_alive() || e.flag(Flag::Sleep) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Titi>().copied() else {
            return;
        };
        match c.mode {
            Mode::S1 if b.rng_draw() < c.chance => {
                b.status(i, j, Status::Sleep, c.hit_sleep);
            }
            // titi_s_3[attack_sleep]: IfTarget(BUFF_OWNER, unit type ENEMY)
            Mode::S3 if b.actors()[j].is_field_enemy() => {
                b.status(i, j, Status::Sleep, c.hit_sleep);
            }
            _ => {}
        }
    });
}
