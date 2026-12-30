use simcore_engine::engine::First;
use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::{group_tag::has_group_tag, *};
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Battle, Buff, DamageEvent, Flag, HealFilter, StatusEvent, TileCoverage, stage::COLS,
};

const S1: &str = "skchr_titi_1";
const S2: &str = "skchr_titi_2";
const S3: &str = "skchr_titi_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const WARD: &str = "titi:ward";
const ALLY_SLEEP: &str = "titi:allySleep";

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

/// S2: the warded units with their ward instance, and the pulse clock.
#[derive(Debug, Default)]
struct Ward {
    targets: Vec<(usize, u64)>,
    acc: Beat,
}

/// S3: each sleeping enemy and the time it fell asleep, kept across redeployments. Entries are numbered so
/// that they are walked in insertion order while some are removed and added.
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
    // She targets and damages sleeping enemies.
    u.profile.hit_sleep = true;
    attack_bonus(s, bb);
    s.attack.enabled = true;
    let hit_sleep = match mode {
        Mode::S3 => n(bb, "attack@sleep", n(bb, "sleep", 5.)),
        _ => n(bb, "attack@sleep", 0.),
    };
    match mode {
        Mode::S1 => {}
        // S2 stops her normal attacks.
        Mode::S2 => s.attack.no_attack = true,
        Mode::S3 => s.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize),
    }
    u.install_owned_hooks = Some(install_titi);
    u.kit_config = Some(std::sync::Arc::new(Titi {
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

/// The unit is on the field.
fn on(a: &Actor) -> bool {
    a.is_alive() && !a.is_hidden()
}

/// S2 封护 multiplies the first talent's effect while it runs.
fn talent_scale(a: &Actor, c: Titi) -> f64 {
    if c.mode == Mode::S2 && a.active {
        c.talent_scale
    } else {
        1.
    }
}

/// The catalogue sleep and this kit's two sleep buffs.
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
    let mut damage = DamageEvent::classified(
        Some(i), DamageType::Arts, amount,
        DamagePath::Ranged,
        AttackType::Buff,
    );
    damage.tags = vec!["talent", tag];
    b.deal_damage(j, damage);
}

fn dream(b: &mut Battle, i: usize, c: Titi) {
    let a = &b.actors()[i];
    let amount = a.attack() * c.dream_scale * talent_scale(a, c);
    let targets: Vec<_> = b.actors().iter().enumerate()
        .filter(|(_, e)| e.is_field_enemy() && e.is_alive() && !e.is_hidden())
        .map(|(j, _)| j).collect();
    let cadence = Cadence::new(1., First::After(0.5));
    for j in b.pulse_targets(i, "titi:dream", b.time(), &targets, cadence) {
        if b.actors()[j].flag(Flag::Sleep) {
            talent_damage(b, i, j, amount, "titiDream");
        }
    }
}

fn vigor(b: &mut Battle, i: usize, c: Titi) {
    let on = b.actors()[i].is_alive() && !b.actors()[i].is_hidden();
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        "titi:vigor",
        i,
        c.vigor_aspd,
        |b, j| {
            let a = &b.actors()[j];
            // alive and deployed, a hidden one too
            on && a.is_operator()
                && a.is_alive()
                && a.hp_ratio() > c.vigor_threshold
                && ["sargon", "minos"].iter().any(|tag| has_group_tag(a, tag))
        },
        |_, _| json!({"aspd": c.vigor_aspd}),
    );
}

// S2: 沉睡 until the skill ends. Other content observes it as a sleep entry.
fn ward(b: &mut Battle, i: usize, a: usize) -> u64 {
    let entered = !holds_sleep(&b.actors()[a]);
    let mut buff = Buff::new_status_as(WARD, "sleep", Value::Null);
    buff.resistible = true;
    buff.flags = json!({"sleep": true});
    b.actor_mut(a).put(buff);
    let seq = b.actors()[a]
        .buffs
        .iter()
        .find(|x| x.key == WARD)
        .map_or(0, |x| x.seq);
    b.release_held(a);
    let mut event = StatusEvent::new(Status::Sleep, f64::INFINITY);
    event.resistible = true;
    b.notify_status_applied(Some(i), a, &event, entered);
    seq
}

// S2 picks the ally of the lowest exact HP ratio, then the most hated, herself left out; judged once at the
// cast.
fn start_ward(b: &mut Battle, i: usize) {
    let ally = b
        .allies_in_grid(i)
        .into_iter()
        .filter(|&j| j != i && b.actors()[j].is_operator() && b.actors()[j].current_hp() > 0.)
        .min_by(|&j, &k| b.heal_order(HealFilter::HpRatioThenHated, j, k));
    let wards: Vec<usize> = std::iter::once(i).chain(ally).collect();
    let targets = wards.into_iter().map(|a| (a, ward(b, i, a))).collect();
    b.actor_mut(i).content_mut().insert(Ward {
        targets,
        acc: Beat::default(),
    });
}

const AURA_IV: f64 = 0.1;
const AURA_DUR: f64 = 0.3;

// S2: every AURA_IV the enemies around a ward sleep AURA_DUR. Each pulse counts as falling asleep
// anew, once per enemy and pulse, unless a longer sleep from elsewhere holds it.
fn pulse_ward(b: &mut Battle, i: usize) {
    let dt = b.dt();
    let Some(state) = b.actor_mut(i).content_mut().get_mut::<Ward>() else {
        return;
    };
    if !state.acc.at_frame_start(dt, Cadence::immediate(AURA_IV)) {
        return;
    }
    let targets = state.targets.clone();
    for (a, _) in targets {
        let ward = &b.actors()[a];
        if !ward.is_alive() || !ward.buffs.iter().any(|x| x.key == WARD) {
            continue;
        }
        let (r, c) = ward.tile();
        let around: Vec<_> = (r - 1..=r + 1).flat_map(|y| (c - 1..=c + 1).map(move |x| (y, x))).collect();
        let near = |a: &Actor| a.is_area_target() && a.overlaps_tiles(&around, TileCoverage::Occupied);
        for e in b.field_foes().filter(|(_, a)| near(a)).map(|(e, _)| e).collect::<Vec<_>>() {
            if b.actors()[e].is_alive() {
                b.status(i, e, Status::Sleep, AURA_DUR);
            }
        }
    }
}

// S2 end: lift the wards this cast placed.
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

// S3 end: lift the 小睡 of every ally this unit saved.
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

// Checked every 0.2 s: the 小睡 ends once healed to full.
fn ally_sleep_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let a = &b.actors()[j];
    if a.current_hp() >= a.max_hp() - 1e-6 {
        b.actor_mut(j).remove_by_seq(buff.seq);
    }
}

// S3: sleeps enemies around `from`, highest taunt first, then the nearest, then spawn order.
fn sleep_others(b: &mut Battle, i: usize, from: usize, c: Titi) {
    let (x, y) = b.actors()[from].position();
    let mut candidates: Vec<usize> = b
        .centre_foes_in_radius((x, y), c.radius)
        .into_iter()
        .filter(|&o| o != from && !super::entlechia::is_candle(b, o))
        .collect();
    b.sort_enemy_targets(i, &mut candidates, None);
    candidates.sort_by_key(|&j| b.actors()[j].flag(Flag::Sleep));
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
        wake_damage(b, i, e, since, c);
        sleep_others(b, i, e, c);
    }
}

fn wake_damage(b: &mut Battle, i: usize, e: usize, since: f64, c: Titi) {
    let scale = c.min_scale
        + (c.max_scale - c.min_scale) * ((b.time() - since) / c.chain_sleep.max(0.1)).min(1.);
    let mut damage = DamageEvent::classified(
        Some(i), DamageType::Arts, b.actors()[i].attack() * scale,
        DamagePath::Ranged,
        AttackType::Buff,
    );
    damage.is_skill = true;
    damage.tags = vec!["skill", "titiWake"];
    b.deal_damage(e, damage);
}

// Count sleep from the start of this skill. Damage enemies still asleep when it ends.
fn count_sleepers(b: &mut Battle, i: usize) {
    let now = b.time();
    let mut state = Asleep::default();
    for (e, a) in b.actors().iter().enumerate() {
        if a.is_field_enemy() && a.is_alive() && a.flag(Flag::Sleep) {
            state.entries.push((state.next, e, now));
            state.next += 1;
        }
    }
    b.actor_mut(i).content_mut().insert(state);
}

fn settle_sleepers(b: &mut Battle, i: usize) {
    let Some(state) = b.actor_mut(i).content_mut().get_mut::<Asleep>().map(std::mem::take) else {
        return;
    };
    if !on(&b.actors()[i]) {
        return;
    }
    let c = config(b, i);
    for (_, e, since) in state.entries {
        if b.actors()[e].is_alive() {
            wake_damage(b, i, e, since, c);
        }
    }
}

fn install_titi(b: &mut Battle, i: usize) {
    let c = config(b, i);
    b.hooks_mut()
        .on_damage_taken
        .from_unit(i, 0, false, |b, i, j, damage, _| {
            let a = &b.actors()[i];
            let e = &b.actors()[j];
            if damage.is_attack()
                && damage.attack_type == AttackType::Normal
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
    b.schedule_periodic(Cadence::immediate(0.1), Some(i), move |b| {
        if b.actors()[i].is_alive() && !b.actors()[i].is_hidden() {
            dream(b, i, c);
        } else {
            b.stop_pulses(i, "titi:dream");
        }
        true
    });
    b.hold_aura_on(i, Watch::ALLIES | Watch::HEALTH, move |b| vigor(b, i, c));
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
    h.on_skill_tick.for_unit(i, |b, i, _| pulse_ward(b, i));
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

// S3 listeners, in order: status applied, tick, kill, fatal hit (priority 5).
fn install_bloom(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            count_sleepers(b, i);
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            settle_sleepers(b, i);
        }
    });
    // sleep applied by anyone counts
    h.on_status_applied
        .on_owned(i, 0, false, |b, _, target, event, _| {
            let i = b.hook_owner().unwrap();
            if event.status != Status::Sleep
                || !b.actors()[target].is_enemy()
                || !b.actors()[i].active
            {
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
    // A lethal hit puts other allies in range to sleep until fully healed or the skill ends.
    h.on_fatal.on_owned(i, fatal_order::TITI_DOZE, false, |b, j, _, _, outcome| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[j];
        if !outcome.is_lethal() || a.is_enemy() || j == i {
            return;
        }
        let unit = &b.actors()[i];
        let (r, col) = a.tile();
        let in_range = u16::try_from(r * COLS + col).is_ok_and(|k| unit.range_keys().contains(&k));
        if !a.is_operator() || !unit.active || !on(unit) || !in_range {
            return;
        }
        outcome.hold();
        let entered = !holds_sleep(a);
        let mut buff = Buff::new_status_as(ALLY_SLEEP, "sleep", Value::Null);
        buff.resistible = true;
        buff.flags = json!({"sleep": true, "undeadable": true});
        buff.ticker = Some(Cadence::delayed(0.2).ticker(i as f64, ally_sleep_tick));
        b.actor_mut(j).put(buff);
        let mut event = StatusEvent::new(Status::Sleep, f64::INFINITY);
        event.resistible = true;
        b.notify_status_applied(Some(i), j, &event, entered);
    });
}

// On a skill attack's hit: S1 rolls attack@prob, S3 always sleeps a target that is not asleep.
pub(super) fn install(h: &mut Hooks) {
    h.on_attack_buffs.on(0, false, |b, i, j, impact| {
        let e = &b.actors()[j];
        if !impact.is_skill() || !e.is_alive() {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Titi>().copied() else {
            return;
        };
        match c.mode {
            Mode::S1 if b.rng_draw() < c.chance => {
                b.status(i, j, Status::Sleep, c.hit_sleep);
            }
            // S3's attack can inflict sleep only on an enemy.
            Mode::S3 if b.actors()[j].is_field_enemy() && !b.actors()[j].flag(Flag::Sleep) => {
                b.status(i, j, Status::Sleep, c.hit_sleep);
            }
            _ => {}
        }
    });
}
