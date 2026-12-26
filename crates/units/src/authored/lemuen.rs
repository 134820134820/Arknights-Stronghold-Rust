use super::*;
use serde_json::json;
use simcore_model::math::hypot;
use simcore_engine::engine::{Actor, AttackType, Battle, Buff, CLIP_FRAME, DamageEvent, Flag};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::collections::{HashMap, HashSet};

pub(super) const SKILLS: &[&str] = &["skchr_lemuen_1", "skchr_lemuen_2", "skchr_lemuen_3"];
const WANTED: &str = "lemuen:wanted";
const AIM: &str = "lemuen:aim";
const RECOVER: &str = "lemuen:recover";
const SHELL_TICK: f64 = 0.3;

#[derive(Debug, Clone, Copy)]
struct Lemuen {
    wanted_interval: f64,
    wanted_scale: f64,
    // Module X talent change: the extra damage scale on her own hits.
    wanted_self_add: f64,
    // Module X trait: minimum distance, maximum distance, damage scale.
    distance: Option<(f64, f64, f64)>,
    extradition_delay: f64,
    extradition_atk: f64,
    ammo: usize,
    ally_ammo: usize,
    hit_sp: f64,
    aim_step: f64,
    aim_max_steps: f64,
    aim_scale: f64,
    aim_growth: f64,
    aim_max: f64,
    aim_duration: f64,
    lock_interval: f64,
    spread: f64,
    radius: [f64; 2],
    shell_scale: [f64; 2],
}

#[derive(Debug)]
struct WantedInstalled;

#[derive(Debug, Default)]
struct Wanted {
    time: HashMap<usize, f64>,
    marks: HashSet<usize>,
}

#[derive(Debug, Default)]
struct Cast {
    aim: Option<(usize, f64)>,
    aim_ready_at: f64,
    locks: Vec<Lock>,
    progress: f64,
}

#[derive(Debug, Clone, Copy)]
struct Lock {
    enemy: usize,
    point: (f64, f64),
    gone: bool,
}

impl Lock {
    fn refresh(&mut self, b: &Battle) {
        let e = &b.actors()[self.enemy];
        if !self.gone && (!e.alive || !e.hidden) {
            self.point = e.position();
            self.gone = !e.alive;
        }
    }
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    k.kind = SkillKind::Ammo;
    k.duration = 0.;
    k.ammo = n(bb, "attack@trigger_time", 5.).max(1.) as usize;
    match k.id.as_str() {
        "skchr_lemuen_1" => {
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
            k.max_targets = Some(2);
            k.ends_on_landing = true;
        }
        "skchr_lemuen_2" => {
            attack_bonus(k, bb);
            push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        _ => {
            k.attack.enabled = true;
            k.attack.no_attack = true;
            k.ally_targets = Some(true);
        }
    }
    let tb = &d["traitBb"];
    let distance = match (tb.get("min_dist"), tb.get("max_dist"), tb.get("damage_scale")) {
        (None, None, None) => None,
        (Some(_), Some(_), Some(_)) => {
            let (min, max) = (n(tb, "min_dist", 0.), n(tb, "max_dist", 0.));
            if !(max > min) {
                return Err(format!("{}: the module's max_dist must exceed min_dist", u.id));
            }
            Some((min, max, n(tb, "damage_scale", 0.)))
        }
        _ => return Err(format!("{}: the module's distance trait is incomplete", u.id)),
    };
    u.install_owned_hooks = Some(install_lemuen);
    u.kit_config = Some(std::sync::Arc::new(Lemuen {
        wanted_interval: n(t0, "interval", 8.),
        wanted_scale: n(t0, "damage_scale", 1.),
        wanted_self_add: n(t0, "damage_scale_add", 0.),
        distance,
        extradition_delay: n(t1, "interval", 20.),
        extradition_atk: n(t1, "atk", 0.),
        ammo: n(t1, "add_count", 0.).max(0.) as usize,
        ally_ammo: n(t1, "ex_add_count", 0.).max(0.) as usize,
        hit_sp: n(&d["traitBb"], "sp", 0.),
        aim_step: n(bb, "attack@interval", 0.25).max(0.05),
        aim_max_steps: n(bb, "attack@trig_cnt", 10.).floor(),
        aim_scale: n(bb, "attack@main_atk_scale", 1.),
        aim_growth: n(bb, "attack@ex_atk_scale", 0.),
        aim_max: n(bb, "attack@fin_atk_scale", 1.),
        aim_duration: n(bb, "attack@aim_duration", 2.5),
        lock_interval: n(bb, "attack@aim_interval", 0.5).max(0.05),
        spread: n(bb, "attack@emit_offset", 0.2).max(0.),
        radius: [
            n(bb, "attack@dist_1", 0.8),
            n(bb, "attack@dist_2", n(bb, "attack@projectile_range", 1.5)),
        ],
        shell_scale: [
            n(bb, "attack@proj_atk_scale_1", 1.),
            n(bb, "attack@proj_atk_scale_2", 1.),
        ],
    }));
    Ok(())
}

fn on_field(a: &Actor) -> bool {
    a.alive && !a.hidden
}

// Laterano operators, by nation or by group, team or secondary affiliation.
fn laterano(a: &Actor) -> bool {
    super::group_tag::has_group_tag(a, "laterano")
}

fn selectable(a: &Actor) -> bool {
    a.is_area_target() && !a.stealthed() && !a.flag(Flag::Sleep)
}

fn reconcile(b: &mut Battle) {
    let marked: HashSet<_> = b
        .ally_indices()
        .map(|i| &b.actors()[i])
        .filter(|a| on_field(a))
        .filter_map(|a| a.content.get::<Wanted>())
        .flat_map(|w| w.marks.iter().copied())
        .collect();
    for j in b.operator_count()..b.actors().len() {
        let a = b.actor_mut(j);
        if !a.is_enemy() {
            continue;
        }
        let present = a.buffs.iter().any(|f| f.key == WANTED);
        if marked.contains(&j) && a.alive {
            if !present {
                a.put(Buff::new(WANTED, Value::Null));
            }
        } else if present {
            a.remove(WANTED);
        }
    }
    refresh_ranges(b);
}

fn refresh_ranges(b: &mut Battle) {
    let targets = wanted_targets(b);
    for i in 0..b.actors().len() {
        if b.actors()[i].unit_config::<Lemuen>().is_some() {
            set_range(b, i, &targets);
        }
    }
}

fn wanted_targets(b: &Battle) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| on_field(a) && a.is_enemy() && a.buffs.iter().any(|f| f.key == WANTED))
        .map(|(j, _)| j)
        .collect()
}

fn set_range(b: &mut Battle, i: usize, targets: &[usize]) {
    b.set_skill_range_targets(
        i,
        if on_field(&b.actors()[i]) {
            targets
        } else {
            &[]
        },
    );
}

fn wanted_pulse(b: &mut Battle) {
    let laterano: Vec<_> = b.ally_indices()
        .filter(|&j| on_field(&b.actors()[j]) && laterano(&b.actors()[j]))
        .collect();
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.alive
                && e.enemy_definition().is_some_and(|d| {
                    matches!(d.rank.as_str(), "ELITE" | "BOSS") || e.spawn_tag() == Some("boss")
                })
        })
        .map(|(j, e)| {
            let in_range = !e.hidden && laterano.iter().any(|&i| b.body_in_current_range(i, j));
            (j, in_range, selectable(e))
        })
        .collect();
    for i in b.ally_indices().collect::<Vec<_>>() {
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Lemuen>().copied().filter(|_| on_field(a)) else {
            continue;
        };
        let w = a.content_mut().get_or_default::<Wanted>();
        for &(j, in_range, targetable) in &enemies {
            if w.marks.contains(&j) {
                continue;
            }
            if !in_range {
                w.time.remove(&j);
            } else if targetable || w.time.contains_key(&j) {
                let age = w.time.entry(j).or_default();
                *age += 0.25;
                if *age >= c.wanted_interval - 1e-9 {
                    w.marks.insert(j);
                }
            }
        }
    }
    reconcile(b);
}

fn end_aim(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<Cast>().aim = None;
    a.remove(AIM);
}

fn aim_tick(b: &mut Battle, i: usize, k: &SkillContent, c: Lemuen) {
    let dt = b.dt();
    let a = &b.actors()[i];
    let Some(state) = a.content.get::<Cast>() else { return };
    if b.time() + 1e-9 < state.aim_ready_at || a.buffs().iter().any(|f| f.key == RECOVER) {
        return;
    }
    let mut aim = state.aim;
    if aim.is_none() {
        b.actor_mut(i).remove(AIM);
    }
    let wanted = |a: &Actor| a.buffs.iter().any(|f| f.key == WANTED);
    if aim.is_some_and(|(j, _)| !on_field(&b.actors()[j]) || !wanted(&b.actors()[j])) {
        end_aim(b, i);
        aim = None;
    }
    let a = &b.actors()[i];
    if !on_field(a) || a.flag(Flag::Stun) {
        return;
    }
    let (j, time) = if let Some(aim) = aim {
        aim
    } else {
        if a.skill_rounds() == 0 {
            return;
        }
        let mut targets: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(_, e)| wanted(e) && selectable(e))
            .map(|(j, _)| j)
            .collect();
        b.sort_enemy_targets(i, &mut targets, Some(TargetPriority::LowDef));
        let Some(&j) = targets.first() else { return };
        let mut aim = Buff::new(AIM, Value::Null);
        aim.flags = json!({"disarm":true});
        b.actor_mut(i).put(aim);
        (j, 0.)
    };
    let time = time + dt;
    let scale = c.aim_max.min(
        c.aim_scale + c.aim_growth * c.aim_max_steps.min(((time + 1e-9) / c.aim_step).floor()),
    );
    let amount = b.actors()[i].attack() * scale;
    let e = &b.actors()[j];
    if time + 1e-9 < c.aim_duration && amount <= e.hp() + e.defense() {
        b.actor_mut(i).content_mut().get_or_default::<Cast>().aim = Some((j, time));
        return;
    }
    end_aim(b, i);
    // The 35-frame recovery separates consecutive S2 locks within this cast.
    let mut recovery = Buff::new(RECOVER, Value::Null);
    recovery.left = 35. * CLIP_FRAME;
    recovery.flags = json!({"disarm":true});
    b.actor_mut(i).put(recovery);
    b.spend_skill_ammo(i, 1, Some(k));
    let mut d = DamageEvent::new(Some(i), DamageType::Phys, amount);
    d.can_dodge = false;
    d.is_skill = true;
    d.tags = vec!["skill", "snipe"];
    b.deal_damage(j, d);
    if b.actors()[i].skill_rounds() == 0 {
        b.end_skill(i);
    }
}

fn lock_tick(b: &mut Battle, i: usize, k: &SkillContent, c: Lemuen) {
    let dt = b.dt();
    let mut state = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Cast>());
    for lock in &mut state.locks {
        lock.refresh(b);
    }
    let a = &b.actors()[i];
    let mut spend = false;
    if on_field(a) && !a.flag(Flag::Stun) {
        state.progress += dt;
        if state.progress + 1e-9 >= c.lock_interval {
            let mut targets =
                b.current_range_targets(i, true, false, Some(TargetPriority::LowDef), 0);
            if targets.is_empty() {
                targets = b.ally_targets_in_keys(i, a.range_keys());
                b.sort_enemy_targets(i, &mut targets, Some(TargetPriority::LowDef));
            }
            if let Some(j) = targets
                .into_iter()
                .min_by_key(|&j| state.locks.iter().filter(|l| l.enemy == j).count())
            {
                state.progress -= c.lock_interval;
                state.locks.push(Lock {
                    enemy: j,
                    point: b.actors()[j].position(),
                    gone: false,
                });
                spend = true;
            } else {
                state.progress = c.lock_interval;
            }
        }
    }
    b.actor_mut(i).content_mut().insert(state);
    if spend && b.spend_skill_ammo(i, 1, Some(k)) {
        b.end_skill(i);
    }
}

fn blast(b: &mut Battle, i: usize, c: Lemuen, atk: f64, x: f64, y: f64) {
    let mut targets: Vec<_> = b
        .foes_in_collider_radius((x, y), c.radius[1])
        .into_iter()
        .map(|j| (j, b.actors()[j].body_distance(x, y)))
        .collect();
    targets.extend(
        b.ally_targets_in_radius(i, (x, y), c.radius[1])
            .into_iter()
            .map(|j| (j, f64::INFINITY)),
    ); // uses the outer scale
    for (j, dist) in targets {
        let mut d = DamageEvent::new(
            Some(i),
            DamageType::Phys,
            atk * c.shell_scale[usize::from(dist > c.radius[0] + 1e-9)],
        );
        d.is_skill = true;
        d.attack_type = AttackType::Splash;
        d.off_target = true;
        d.tags = vec!["skill", "bombard"];
        b.deal_damage(j, d);
    }
}

fn fire(
    b: &mut Battle,
    i: usize,
    c: Lemuen,
    seq: u32,
    atk: f64,
    mut pending: std::vec::IntoIter<Lock>,
) {
    let a = &b.actors()[i];
    if !on_field(a) || a.deployment() != seq {
        return;
    }
    let Some(mut mark) = pending.next() else {
        return;
    };
    mark.refresh(b);
    let a = -c.spread + b.rng_draw() * (c.spread * 2.);
    let d = -c.spread + b.rng_draw() * (c.spread * 2.);
    let (dy, dx) = match b.actors()[i].dir.as_str() {
        "UP" => (d, -a),
        "DOWN" => (-d, a),
        "LEFT" => (-a, -d),
        _ => (a, d),
    };
    let (x, y) = (mark.point.0 + dx, mark.point.1 + dy);
    b.after_effect(SHELL_TICK, false, move |b| blast(b, i, c, atk, x, y));
    if pending.len() > 0 {
        b.after_effect(SHELL_TICK, false, move |b| fire(b, i, c, seq, atk, pending));
    }
}

fn install_lemuen(b: &mut Battle, i: usize) {
    if b.content().get::<WantedInstalled>().is_none() {
        b.content_mut().insert(WantedInstalled);
        install_wanted(b.hooks_mut());
        b.every_effect(0.25, false, |b| {
            wanted_pulse(b);
            true
        });
    }
    let distance = b.actors()[i].unit_config::<Lemuen>().unwrap().distance;
    let h = b.hooks_mut();
    // Every hit she deals, of any damage type, gains damage_scale x the share of the distance
    // between min_dist and max_dist (centre to centre), after defence.
    if let Some((min, max, scale)) = distance {
        h.on_damage_hit.on_owned(i, 0, false, move |b, j, d| {
            let i = b.hook_owner().unwrap();
            if d.source != Some(i) || d.kind == DamageType::Heal {
                return;
            }
            let ((x0, y0), (x1, y1)) = (b.actors()[i].position(), b.actors()[j].position());
            let dist = hypot(x1 - x0, y1 - y0);
            d.multiplier *= 1. + scale * (dist.min(max) - min).max(0.) / (max - min);
        });
    }
    h.on_tick.watch(i, Watch::ANYONE, |b, _| {
        let i = b.hook_owner().unwrap();
        let targets = wanted_targets(b);
        set_range(b, i, &targets);
    });
    h.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let targets = wanted_targets(b);
            set_range(b, i, &targets);
        }
    });
    h.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let c = *a.unit_config::<Lemuen>().unwrap();
        let seq = a.deployment();
        b.after_effect(c.extradition_delay, false, move |b| {
            let a = b.actor_mut(i);
            if on_field(a) && a.deployment() == seq && c.extradition_atk != 0. {
                a.put(Buff::new(
                    "lemuen:extradition",
                    json!({"atkPct":c.extradition_atk}),
                ));
            }
        });
    });
    h.on_skill_start.on_owned(i, 0, false, |b, i, k| {
        if k.kind != SkillKind::Ammo || k.no_events {
            return;
        }
        let owner = b.hook_owner().unwrap();
        let a = &b.actors()[owner];
        let c = a.unit_config::<Lemuen>().unwrap();
        if !on_field(a) || b.time() - a.deployed_at() < c.extradition_delay - 1e-6 {
            return;
        }
        let rounds = if i == owner {
            c.ammo
        } else if !b.actors()[i].is_enemy() && laterano(&b.actors()[i]) {
            c.ally_ammo
        } else {
            0
        };
        if rounds > 0 {
            b.actor_mut(i).add_ammo(rounds);
        }
    });
    h.on_main_attack_hit.on_owned(i, 0, false, |b, i, j, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Lemuen>()
            && !a.active
            && b.actors()[j].alive
        {
            b.gain_skill_points(i, c.hit_sp, SpSource::Trait, SpGainOptions::default());
        }
    });
    h.on_skill_open.on_owned(i, 0, false, |b, i, k| {
        let dt = b.dt();
        if b.hook_owner() != Some(i) {
            return;
        }
        let aim_ready_at = b.time() + 2. * dt;
        let a = b.actor_mut(i);
        if let Some(c) = a.unit_config::<Lemuen>().copied() {
            a.content_mut().insert(Cast {
                aim_ready_at,
                progress: c.lock_interval,
                ..Cast::default()
            });
            if k.id == SKILLS[1] {
                let mut wait = Buff::new(AIM, Value::Null);
                wait.flags = json!({"disarm":true});
                a.put(wait);
            }
        }
    });
    h.on_skill_tick.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Lemuen>().copied() else {
            return;
        };
        match k.id.as_str() {
            "skchr_lemuen_2" => aim_tick(b, i, k, c),
            "skchr_lemuen_3" => lock_tick(b, i, k, c),
            _ => {}
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lemuen>().copied() else {
            return;
        };
        let (seq, atk, up) = (a.deployment(), a.attack(), on_field(a));
        let mut locks =
            std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Cast>().locks);
        locks.truncate(33);
        end_aim(b, i);
        b.actor_mut(i).remove(RECOVER);
        if up && !locks.is_empty() {
            fire(b, i, c, seq, atk, locks.into_iter());
        }
    });
}

fn install_wanted(h: &mut Hooks) {
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Lemuen>().is_some() {
            b.actor_mut(i).content_mut().insert(Wanted::default());
            reconcile(b);
        }
    });
    // Every Laterano hit on a wanted enemy is scaled, whatever its damage type.
    h.on_damage_hit.on(0, false, |b, j, d| {
        if !d
            .source
            .is_some_and(|i| !b.actors()[i].is_enemy() && laterano(&b.actors()[i]))
            || !b.actors()[j].buffs.iter().any(|f| f.key == WANTED)
        {
            return;
        }
        // Damage from 蕾缪安 herself takes her own scale.
        let own = d
            .source
            .and_then(|i| b.actors()[i].unit_config::<Lemuen>())
            .filter(|c| c.wanted_self_add != 0.)
            .map(|c| c.wanted_scale + c.wanted_self_add);
        if let Some(scale) = own.or_else(|| {
            b.ally_indices()
                .map(|i| &b.actors()[i])
                .filter(|a| on_field(a))
                .filter_map(|a| a.unit_config::<Lemuen>().map(|c| c.wanted_scale))
                .reduce(f64::max)
        }) {
            d.multiplier *= scale;
        }
    });
}
