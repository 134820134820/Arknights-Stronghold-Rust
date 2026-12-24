use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, DamageCancellation, DamageEvent, EnemyShotTarget, Flag, ReturnProgress,
    ReturningAttack, SpGainOptions, SpSource,
    hooks::{Hooks, Subscription},
};
use simcore_model::{grid::rotate_offset, math::hypot};
use std::collections::BTreeMap;

const S1: &str = "skchr_narant_1";
const S2: &str = "skchr_narant_2";
const S3: &str = "skchr_narant_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const LOOT: &str = "talent:narant:loot";
const STOLEN: &str = "narant:stolen";
const CALM: &str = "talent:narant:calm";

#[derive(Clone, Copy, Debug)]
struct Narantuya {
    steal: [f64; 2],
    cap: [f64; 2],
    near_steals: usize,
    miss: [f64; 2],
    calm_atk: f64,
    calm_interval: f64,
    near_scale: f64,
    catch_interval: usize,
    catch_sp: f64,
    bounces: usize,
    ahead: f64,
    pass_radius: f64,
    pass_scale: f64,
    recall_targets: usize,
    recall_scale: f64,
    sluggish: f64,
}

#[derive(Debug)]
struct Stash {
    loot: [f64; 2],
    hurt_at: f64,
    caught: usize,
}

impl Default for Stash {
    fn default() -> Self {
        Self {
            loot: [0.; 2],
            hurt_at: f64::NEG_INFINITY,
            caught: 0,
        }
    }
}

#[derive(Debug, Default)]
struct Thieves(BTreeMap<usize, [f64; 2]>);

#[derive(Debug)]
struct LastMiss(u32, bool);
#[derive(Debug)]
struct MissInstalled;

#[derive(Debug)]
struct Passing {
    id: u64,
    source: usize,
    path: ReturnProgress,
    attack: Option<u32>,
    deployment: u32,
    victims: Vec<usize>,
    tick: Option<Subscription>,
}

#[derive(Debug, Default)]
struct Returns {
    passes: Vec<Passing>,
    next: u64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let talent = &d["namedTalents"];
    let t0 = &talent[0]["bb"];
    let t1 = &talent[1]["bb"];
    let hidden = &d["moduleTalents"];
    k.attack.enabled = true;
    k.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
    if k.id == S1 {
        k.kind = SkillKind::Toggle;
        let shrink = (-n(bb, "ability_range_forward_extend", -1.).round()).max(0.) as i32;
        // The range loses its farthest tiles in each row separately.
        let mut far = BTreeMap::new();
        for &[r, col] in &unit.range {
            far.entry(r)
                .and_modify(|v: &mut i32| *v = (*v).max(col))
                .or_insert(col);
        }
        k.range = Some(
            unit.range
                .iter()
                .copied()
                .filter(|[r, col]| *col <= far[r] - shrink)
                .collect(),
        );
    }
    if k.id == S3 {
        k.attack.hits = Some(n(bb, "cnt", 3.).floor().max(1.) as usize);
    }
    let p = n(t1, "prob", 0.);
    if p != 0. {
        unit.talents.push(Talent::Permanent {
            key: "talent:narant:dodge".into(),
            mods: vec![("dodgePhys".into(), p), ("dodgeArts".into(), p)],
        });
    }
    let near_steals = string(&d["talents"][0], "description", "")
        .split_once("偷取触发")
        .and_then(|(_, right)| right.split_once("次"))
        .and_then(|(count, _)| count.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    unit.kit_config = Some(std::sync::Arc::new(Narantuya {
        steal: [n(t0, "attack@steal_atk", 0.), n(t0, "attack@steal_def", 0.)],
        cap: [
            n(t0, "attack@steal_atk_max", f64::INFINITY),
            n(t0, "attack@steal_def_max", f64::INFINITY),
        ],
        near_steals,
        miss: [
            n(t1, "damage_hitrate_physical", 0.).abs(),
            n(t1, "damage_hitrate_magical", 0.).abs(),
        ],
        calm_atk: n(hidden, "atk", 0.),
        calm_interval: n(hidden, "interval", 0.),
        near_scale: n(tb, "atk_scale", 1.),
        catch_interval: n(tb, "come_back_cnt", 0.).floor().max(0.) as usize,
        catch_sp: n(tb, "sp", 0.),
        bounces: n(bb, "attack@times", 3.).floor().max(1.) as usize,
        ahead: n(bb, "attack@move_ahead_time", 0.5).max(0.),
        pass_radius: n(bb, "attack@projectile_range", 1.),
        pass_scale: n(bb, "attack@atk_scale_comeback", 1.),
        recall_targets: n(bb, "attack@aoe.max_target", 3.).floor().max(1.) as usize,
        recall_scale: n(bb, "atk_scale_aoe", 1.),
        sluggish: if k.id == S2 {
            n(bb, "attack@sluggish", 1.)
        } else {
            n(bb, "sluggish", 0.)
        },
    }));
    Ok(())
}

fn up(a: &Actor) -> bool {
    a.alive && !a.hidden
}

// For a large enemy the distance is measured to the nearest tile its body occupies.
fn near(a: &Actor, enemy: &Actor) -> bool {
    enemy.body_tile_reach(a.tile()) <= 1
}

fn miss_hit(b: &mut Battle, _: usize, hit: &mut DamageEvent) {
    let Some(i) = hit.source else { return };
    if hit.cancel || !hit.is_attack || !b.actors()[i].is_enemy() {
        return;
    }
    let kind = match hit.kind {
        DamageType::Phys => 0,
        DamageType::Arts => 1,
        _ => return,
    };
    let previous = hit.source_attack.and_then(|id| {
        b.actors()[i]
            .content()
            .get::<LastMiss>()
            .filter(|last| last.0 == id)
            .map(|last| last.1)
    });
    let miss = previous.unwrap_or_else(|| {
        let cut = b
            .actors()
            .iter()
            .filter(|actor| up(actor) && near(actor, &b.actors()[i]))
            .filter_map(|actor| actor.unit_config::<Narantuya>().map(|c| c.miss[kind]))
            .fold(0., f64::max)
            .min(1.);
        let miss = cut > 0. && b.rng_draw() < cut;
        if let Some(id) = hit.source_attack {
            b.actor_mut(i).content_mut().insert(LastMiss(id, miss));
        }
        miss
    });
    if miss && hit.cancel_for(DamageCancellation::Miss) {
        b.stop_propagation();
    }
}

fn apply_loss(b: &mut Battle, j: usize) {
    let target = b.actor_mut(j);
    let Some(thieves) = target.content().get::<Thieves>() else {
        return;
    };
    let [atk, def] = thieves
        .0
        .values()
        .fold([0., 0.], |[atk, def]: [f64; 2], [a, d]| {
            [atk.max(*a), def.max(*d)]
        });
    if atk <= 0. && def <= 0. {
        target.remove(STOLEN);
    } else {
        target.put(Buff::new(STOLEN, json!({"atkFlat": -atk, "defFlat": -def})));
    }
}

fn steal(b: &mut Battle, i: usize, j: usize, c: Narantuya) {
    // Stolen stats add up per thief; for each stat the enemy suffers only the strongest thief's total.
    let times = if near(&b.actors()[i], &b.actors()[j]) {
        c.near_steals
    } else {
        1
    };
    let per = b
        .actor_mut(j)
        .content_mut()
        .get_or_default::<Thieves>()
        .0
        .entry(i)
        .or_default();
    for _ in 0..times {
        for a in 0..2 {
            per[a] = (per[a] + c.steal[a]).min(c.cap[a]);
        }
    }
    let source = b.actor_mut(i);
    let loot = &mut source.content_mut().get_or_default::<Stash>().loot;
    for _ in 0..times {
        for a in 0..2 {
            loot[a] = (loot[a] + c.steal[a]).min(c.cap[a]);
        }
    }
    let [atk, def] = *loot;
    source.put(Buff::new(LOOT, json!({"atkFlat": atk, "defFlat": def})));
    apply_loss(b, j);
}

fn selectable(b: &Battle, i: usize, j: usize) -> bool {
    b.can_target_with_profile(i, j) && !b.actors()[j].flag(Flag::Sleep)
}

fn bounce(
    b: &mut Battle,
    i: usize,
    flight: ReturningAttack,
    on: Option<usize>,
    point: (f64, f64),
    mut seen: Vec<usize>,
    left: usize,
) {
    if let Some(on) = on {
        seen.push(on);
    }
    if left > 0 && flight.home(b) {
        // A bounce looks for its next target within 1.7 tiles.
        let (x, y) = point;
        let target = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(j, a)| Some(*j) != on && selectable(b, i, *j) && a.overlaps_circle(x, y, 1.7))
            .map(|(j, a)| {
                let (ex, ey) = a.position();
                (
                    j,
                    seen.contains(&j),
                    (ex - x) * (ex - x) + (ey - y) * (ey - y),
                )
            })
            .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
        if let Some((target, _, _)) = target {
            b.projectile_from(i, point, target, 6., true, move |b, target, x, y| {
                if let Some(j) = target {
                    flight.hit(b, j, (x, y));
                }
                bounce(b, i, flight.clone(), target, (x, y), seen.clone(), left - 1);
            });
            return;
        }
    }
    flight.come_back(b, point);
}

fn dash(b: &mut Battle, i: usize, flight: ReturningAttack, point: (f64, f64), ahead: f64) {
    let a = &b.actors()[i];
    let (sx, sy) = a.position();
    let (x, y) = point;
    let (dx, dy) = (x - sx, y - sy);
    let len = hypot(dx, dy);
    let (dx, dy) = if len > 1e-9 {
        (dx / len, dy / len)
    } else {
        let (row, col) = rotate_offset((0, 1), a.direction());
        (f64::from(col), f64::from(row))
    };
    // The outward flight covers one tile per second.
    let end = EnemyShotTarget::Point(x + dx * ahead, y + dy * ahead);
    let deployment = a.deployment();
    b.projectile_from(i, point, end, 1., true, move |b, _, x, y| {
        if let Some(path) = flight.come_back(b, (x, y)) {
            // Each return checks for hits on its own, from the moment it begins.
            let returns = b.content_mut().get_or_default::<Returns>();
            returns.next += 1;
            let id = returns.next;
            let tick = b
                .hooks_mut()
                .on_tick
                .on_owned(i, 0, false, move |b, _| hit_passing(b, id));
            b.content_mut()
                .get_or_default::<Returns>()
                .passes
                .push(Passing {
                    id,
                    source: i,
                    path,
                    attack: flight.attack_id(),
                    deployment,
                    victims: Vec::new(),
                    tick: Some(tick),
                });
        }
    });
}

fn hit_passing(b: &mut Battle, id: u64) {
    let passes = &mut b.content_mut().get_or_default::<Returns>().passes;
    let Some(at) = passes.iter().position(|pass| pass.id == id) else {
        return;
    };
    let mut pass = passes.remove(at);
    let i = pass.source;
    let keep = b.actors()[i]
        .unit_config::<Narantuya>()
        .copied()
        .is_some_and(|c| {
            let ((x, y), home) = pass.path.position();
            let targets: Vec<_> = b
                .actors()
                .iter()
                .enumerate()
                .filter_map(|(j, a)| {
                    (!pass.victims.contains(&j)
                        && selectable(b, i, j)
                        && a.overlaps_circle(x, y, c.pass_radius))
                    .then_some(j)
                })
                .collect();
            for j in targets {
                if b.actors()[j].alive {
                    pass.victims.push(j);
                    let mut hit = DamageEvent::new(
                        Some(i),
                        DamageType::Phys,
                        b.actors()[i].attack() * c.pass_scale,
                    );
                    hit.is_attack = true;
                    hit.is_skill = true;
                    hit.source_attack = pass.attack;
                    hit.tags = vec!["skill", "narant:comeback"];
                    b.deal_damage(j, hit);
                }
            }
            !home && b.actors()[i].alive && b.actors()[i].deployment() == pass.deployment
        });
    if keep {
        let passes = &mut b.content_mut().get_or_default::<Returns>().passes;
        let at = at.min(passes.len());
        passes.insert(at, pass);
    } else if let Some(tick) = pass.tick.take() {
        tick.remove();
    }
}

fn sync_calm(b: &mut Battle, i: usize, c: Narantuya) {
    let now = b.time();
    let a = b.actor_mut(i);
    let hurt = a
        .content()
        .get::<Stash>()
        .map_or(f64::NEG_INFINITY, |s| s.hurt_at);
    let present = a.buffs().iter().any(|buff| buff.key == CALM);
    if c.calm_atk <= 0. || c.calm_interval <= 0. {
        return;
    }
    let wanted = up(a) && now - hurt >= c.calm_interval - 1e-9;
    if wanted && !present {
        a.put(Buff::new(CALM, json!({"atkPct": c.calm_atk})));
    } else if present && !wanted {
        a.remove(CALM);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Narantuya>() else {
            return;
        };
        if c.miss.iter().any(|&p| p > 0.) && b.content().get::<MissInstalled>().is_none() {
            b.content_mut().insert(MissInstalled);
            b.hooks_mut().on_damage_hit.on(300, false, miss_hit); // miss rolls run early
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let Some(i) = b.hook_owner() else { return };
            let Some(c) = b.actors()[i].unit_config::<Narantuya>().copied() else {
                return;
            };
            sync_calm(b, i, c);
        });
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            if let Some(c) = b.actors()[i].unit_config::<Narantuya>().copied() {
                sync_calm(b, i, c);
            }
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Narantuya>().copied() else {
            return;
        };
        let s = b.actor_mut(i).content_mut().get_or_default::<Stash>();
        s.loot = [0.; 2];
        s.hurt_at = f64::NEG_INFINITY;
        // This also runs at the opening deployment.
        sync_calm(b, i, c);
    });
    h.on_damage_hit.on(0, false, |b, j, hit| {
        if let Some(i) = hit.source
            && hit.is_attack
            && b.actors()[j].is_enemy()
            && near(&b.actors()[i], &b.actors()[j])
            && let Some(c) = b.actors()[i].unit_config::<Narantuya>()
        {
            hit.amount *= c.near_scale;
        }
    });
    h.on_damage_before_apply.on(0, false, |b, j, hit, _| {
        let Some(i) = hit
            .source
            .filter(|_| hit.is_attack && b.actors()[j].is_enemy())
        else {
            return;
        };
        if up(&b.actors()[i])
            && let Some(c) = b.actors()[i].unit_config::<Narantuya>().copied()
            && c.steal.iter().any(|&v| v > 0.)
        {
            steal(b, i, j, c);
        }
    });
    h.on_damage_taken.on(0, false, |b, j, hit, amount| {
        if amount > 0.
            && !hit.tags.contains(&"hpLoss")
            && b.actors()[j].unit_config::<Narantuya>().is_some()
        {
            let now = b.time();
            b.actor_mut(j)
                .content_mut()
                .get_or_default::<Stash>()
                .hurt_at = now;
        }
    });
    h.on_death_context.on(0, false, |b, i, _, _, _| {
        if b.actors()[i].unit_config::<Narantuya>().is_none() {
            return;
        }
        for j in 0..b.actors().len() {
            if b.actor_mut(j)
                .content_mut()
                .get_mut::<Thieves>()
                .is_some_and(|thieves| thieves.0.remove(&i).is_some())
                && b.actors()[j].alive
            {
                apply_loss(b, j);
            }
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, target, impact| {
        let actor = &b.actors()[i];
        if impact.is_skill()
            && actor.skill_definition().is_some_and(|k| k.id == S2)
            && let Some(c) = actor.unit_config::<Narantuya>().copied()
        {
            b.status(i, target, Status::Sluggish, c.sluggish);
        }
    });
    h.on_boomerang_onward
        .on(0, false, |b, i, flight, target, point, handled| {
            if *handled || !flight.is_skill() {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Narantuya>().copied() else {
                return;
            };
            match a.skill_definition().map(|k| k.id.as_str()) {
                Some(S1) => bounce(b, i, flight.clone(), target, point, Vec::new(), c.bounces),
                Some(S2) => dash(b, i, flight.clone(), point, c.ahead),
                _ => return,
            }
            *handled = true;
        });
    h.on_boomerang_caught.on(0, false, |b, i, flight, _| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Narantuya>().copied() else {
            return;
        };
        let s3 = flight.is_skill() && a.skill_definition().is_some_and(|k| k.id == S3);
        if c.catch_interval > 0 && c.catch_sp > 0. {
            let count = if s3 {
                a.skill_definition()
                    .and_then(|k| k.attack.hits)
                    .unwrap_or(1)
            } else {
                1
            };
            let s = &mut b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Stash>()
                .caught;
            let awards = (*s + count) / c.catch_interval;
            *s = (*s + count) % c.catch_interval;
            for _ in 0..awards {
                b.gain_skill_points(i, c.catch_sp, SpSource::Module, SpGainOptions::default());
            }
        }
        if s3 {
            // The blast covers the 3x3 tiles around the catcher's current tile.
            const AROUND: [[i32; 2]; 9] = [
                [-1, -1],
                [-1, 0],
                [-1, 1],
                [0, -1],
                [0, 0],
                [0, 1],
                [1, -1],
                [1, 0],
                [1, 1],
            ];
            for j in b
                .grid_targets(i, &AROUND, false)
                .into_iter()
                .filter(|&j| !b.actors()[j].flag(Flag::Sleep))
                .take(c.recall_targets)
                .collect::<Vec<_>>()
            {
                let mut hit = DamageEvent::new(
                    Some(i),
                    DamageType::Phys,
                    b.actors()[i].attack() * c.recall_scale,
                );
                hit.is_skill = true;
                hit.tags = vec!["skill", "narant:blast"];
                b.deal_damage(j, hit);
                b.status(i, j, Status::Sluggish, c.sluggish);
            }
        }
    });
}
