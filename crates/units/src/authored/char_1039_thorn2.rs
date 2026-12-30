use simcore_engine::engine::First;
use simcore_engine::engine::Schedule;
use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::{Map, json};
use simcore_engine::engine::{AttackType, Attr, Battle, Buff, DamageEvent, Flag, HealFilter, hooks::Hooks, Grant};
use simcore_model::{
    grid::{Grid, Tile},
    math::hypot,
};

const S1: &str = "skchr_thorn2_1";
const S2: &str = "skchr_thorn2_2";
const S3: &str = "skchr_thorn2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Debug)]
struct Thorn {
    extra_anchor: bool,
    cached_scale: f64,
    extend: f64,
    road: usize,
    ally_speed: f64,
    ally_road: f64,
    enemy_speed: f64,
    enemy_road: f64,
    sp: f64,
    duration: f64,
    radius: f64,
    growth: f64,
    travel: f64,
    speed: f64,
    heal_taken: f64,
    regen_taken: f64,
    regen: f64,
    def: f64,
    anchors: usize,
    interval: f64,
    steps: f64,
    arts: [f64; 3],
    sea_atk: [f64; 3],
    sea_def: [f64; 3],
    sea_res: [f64; 3],
}

#[derive(Debug, Clone)]
enum Kind {
    Guard(Tile, u32),
    Tide(f64, f64, u32),
    Sea(Vec<(f64, f64)>),
}

#[derive(Debug)]
struct Zone {
    kind: Kind,
    x: f64,
    y: f64,
    elapsed: f64,
    attack: f64,
    acc: Beat,
    duration: f64,
}

#[derive(Debug, Default)]
struct Zones {
    zones: Vec<Zone>,
    seq: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let sd = &d["skill"];
    let bb = &sd["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tm = &d["moduleTalents"];
    let v = |key, fallback| n(bb, key, fallback);
    let ramp = |base, step, cap| [v(base, 0.), v(step, 0.), v(cap, 0.)];
    let atk = n(t0, "atk", 0.);
    if atk != 0. {
        unit.talents.push(Talent::Permanent {
            key: "thorn2:mind".into(),
            mods: vec![("atkPct".into(), atk)],
        });
    }
    skill.kind = instant_kind(skill.charges);
    if skill.id == S1 {
        skill.rule = SkillTrigger::SpFull;
    } else if skill.id == S2 {
        skill.ally_targets = Some(true);
    } else if skill.id == S3 {
        if let Some(range) = grid(&sd["rangeGrid"]) {
            unit.range = range;
        }
    }
    // S2 on enemies: the flat and the by-max-HP regeneration
    // are both scaled by factors from the skill blackboard.
    // The engine keeps one regeneration total, so both scalers must agree.
    let regen_taken = if skill.id == S2 {
        let flat = 1. + need(bb, "hp_recovery_per_sec", &unit.id)?;
        if flat != 1. + need(bb, "hp_recovery_per_sec_by_max_hp_ratio", &unit.id)? {
            return Err(format!("{}: S2 must scale flat and by-max-HP regeneration equally", unit.id));
        }
        flat
    } else {
        1. + v("hp_recovery_per_sec", 0.)
    };
    unit.kit_config = Some(std::sync::Arc::new(Thorn {
        extra_anchor: d["loadout"]["moduleId"] == "uniequip_003_thorn2" && unit.tier == 6,
        cached_scale: n(&d["traitBb"], "atk_up", 1.),
        extend: n(t0, "projectile_extend", 0.).min(n(t0, "projectile_extend_max", f64::INFINITY)),
        road: n(t1, "cnt", 6.) as usize,
        ally_speed: n(t1, "attack_speed_ally", 0.),
        ally_road: n(t1, "attack_speed_ally_extra", 0.),
        enemy_speed: n(t1, "attack_speed_enemy", 0.),
        enemy_road: n(t1, "attack_speed_enemy_extra", 0.),
        sp: n(tm, "sp_recovery_per_sec", 0.),
        duration: v(
            "projectile_delay_time",
            if skill.id == S1 {
                6.
            } else if skill.id == S3 {
                19.
            } else {
                v("remaining_time", 12.)
            },
        ),
        radius: v("projectile_range", 1.1),
        growth: v("value", 0.),
        travel: v("remaining_time", 12.),
        speed: v("projectile_move_speed", 0.),
        heal_taken: v("heal_scale", 1.).max(0.),
        regen_taken: regen_taken.max(0.),
        regen: if skill.id == S1 {
            v("hp_recovery_per_sec_ratio", 0.)
        } else {
            v("hp_recovery_per_sec_ratio_chr", 0.)
        },
        def: v("def", 0.),
        anchors: v("max_target_token", 3.).max(1.) as usize,
        interval: v("interval", 1.).max(0.1),
        steps: v("max_stack_cnt", 15.).max(0.),
        arts: ramp("atk_scale", "atk_scale_per_interval", "max_atk_scale"),
        sea_atk: ramp("atk", "atk_per_interval", "max_atk"),
        sea_def: ramp("def", "def_per_interval", "max_def"),
        sea_res: ramp(
            "magic_resistance",
            "magic_resistance_per_interval",
            "max_magic_resistance",
        ),
    }));
    unit.install_owned_hooks = Some(install_timers);
    Ok(())
}

fn allies(b: &Battle, i: usize) -> impl Iterator<Item = usize> + '_ {
    b.actors()
        .iter()
        .enumerate()
        .filter(move |&(j, a)| {
            !a.is_enemy()
                && a.alive
                && !a.hidden
                && !a.device
                && (i == j || !a.flag(Flag::Isolated))
        })
        .map(|(j, _)| j)
}

impl Thorn {
    fn tide_radius(&self, elapsed: f64) -> f64 {
        self.radius * (1. + self.growth * elapsed.min(self.travel))
    }
}

fn tide_foes(b: &Battle, x: f64, y: f64, radius: f64) -> impl Iterator<Item = usize> + '_ {
    b.actors()
        .iter()
        .enumerate()
        .filter(move |(_, a)| a.is_area_target() && !a.stealthed() && a.overlaps_circle(x, y, radius))
        .map(|(j, _)| j)
}

fn apply(b: &mut Battle, target: usize, key: &str, span: f64, mods: Value, source: Option<usize>) {
    let mut buff = Buff::new(key, mods);
    buff.left = span;
    buff.source = source;
    b.actor_mut(target).put(buff);
}

fn roads(grid: &Grid, (r, c): Tile) -> usize {
    if !grid.ground_terrain((r, c)) {
        return 0;
    }
    let run = |dr, dc| {
        (1..)
            .take_while(|d| grid.ground_terrain((r + dr * d, c + dc * d)))
            .count()
    };
    1 + (run(0, 1) + run(0, -1)).max(run(1, 0) + run(-1, 0))
}

fn forward_tile(b: &Battle, i: usize) -> Option<Tile> {
    let a = &b.actors()[i];
    let (r, c) = a.tile();
    let (fr, fc) = a.front_tile();
    let (dr, dc) = (fr - r, fc - c);
    b.range_tiles_of(i)
        .filter(|&p| b.battlefield().inside(p))
        .filter_map(|(y, x)| {
            let distance = (y - r) * dr + (x - c) * dc;
            (distance > 0 && (y - r) * dc == (x - c) * dr).then_some((distance, (y, x)))
        })
        .max()
        .map(|(_, p)| p)
}

#[derive(Debug, Default)]
struct ExtraAnchor(Option<Tile>);

fn deploy_anchor(b: &mut Battle, i: usize, _: bool) {
    if b.hook_owner() != Some(i) {
        return;
    }
    b.actor_mut(i).content_mut().insert(ExtraAnchor(None));
    let Some(tile) = forward_tile(b, i) else { return };
    let seq = b.actors()[i].deployment();
    // Existing polygons retain their shape. Only the current deployment grants extra vision.
    b.after_effect(0.5, false, move |b| {
        let a = &b.actors()[i];
        if a.alive && a.deployment() == seq {
            b.actor_mut(i).content_mut().insert(ExtraAnchor(Some(tile)));
            vision(b, i);
        }
    });
}

fn vision(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let on = a.alive;
    let c = a.unit_config::<Thorn>().unwrap().clone();
    let anchor = a.content().get::<ExtraAnchor>().and_then(|t| t.0);
    let enhanced = |b: &Battle, p: Tile| {
        anchor.is_some_and(|(r, col)| (r - p.0).abs() <= 1 && (col - p.1).abs() <= 1)
            || roads(b.battlefield(), p) >= c.road
    };
    let eligible = b.aura_allies(i, "thorn2:vision", on, |_, _| true);
    let roadside = b.aura_members(
        i,
        "thorn2:roadside",
        |b, j| {
            let e = &b.actors()[j];
            on && e.is_enemy() && e.alive && !e.hidden && enhanced(b, e.tile())
        },
        |b, j| !b.actors()[j].is_target_free(),
    );
    let buffs: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|_| on)
        .filter_map(|(j, a)| {
            if eligible.contains(&j) {
                let road = if enhanced(b, a.tile()) { c.ally_road } else { 0. };
                return Some((j, c.ally_speed, road));
            }
            let base = if a.is_enemy() && a.alive && !a.hidden && !a.is_target_free() { c.enemy_speed } else { 0. };
            let road = if roadside.contains(&j) { c.enemy_road } else { 0. };
            (base != 0. || road != 0.).then_some((j, base, road))
        })
        .collect();
    let all = 0..b.actors().len();
    let given = |j: usize| buffs.iter().find(|&&(k, ..)| k == j);
    b.lease_strongest_by(
        all.clone(),
        "thorn2:vision",
        i,
        |_, j| given(j).map(|&(_, base, _)| base).filter(|&v| v != 0.),
        |_, _, amount| json!({"aspd":amount}),
    );
    // the roadside share is a buff of its own, ranked by its attack speed
    b.lease_strongest_by(
        all,
        "thorn2:roadside",
        i,
        |_, j| given(j).map(|&(.., road)| road).filter(|&v| v != 0.).map(|v| Grant::ranked(v, v.abs())),
        |_, _, amount| json!({"aspd":amount}),
    );
}

fn start(b: &mut Battle, i: usize, skill: &str) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Thorn>() else {
        return;
    };
    let nearby: Vec<_> = allies(b, i).filter(|&j| b.in_current_range(i, j)).collect();
    let duration = c.duration
        + if nearby
            .iter()
            .any(|&j| i != j && b.actors()[j].is_operator())
        {
            c.extend
        } else {
            0.
        };
    let mut pending = Vec::new();
    if skill == S1 {
        if let Some(j) = nearby
            .into_iter()
            .filter(|&j| b.actors()[j].hp() > 0.)
            .min_by(|&j, &k| b.heal_order(HealFilter::HpRatioNewestFirst, j, k))
        {
            let t = &b.actors()[j];
            pending.push((Kind::Guard(t.tile(), 0), t.x, t.y));
        }
    } else if skill == S2 {
        let position = b
            .current_range_targets(i, false, true, None, 1)
            .first()
            .or(b.ally_targets_in_keys(i, a.range_keys()).first())
            .map(|&j| b.actors()[j].tile())
            .map(|(row, col)| (f64::from(col), f64::from(row)))
            .or_else(|| forward_tile(b, i).map(|(r, c)| (f64::from(c), f64::from(r))));
        if let Some((x, y)) = position {
            let (dx, dy) = (x - a.x, y - a.y);
            let len = hypot(dx, dy);
            let len = if len == 0. { 1. } else { len };
            pending.push((
                Kind::Tide(dx / len * c.speed, dy / len * c.speed, 0),
                x,
                y,
            ));
        }
    } else if skill == S3 {
        let mut anchors: Vec<_> = allies(b, i)
            .filter(|&j| b.actors()[j].is_operator() && b.in_current_range(i, j))
            .collect();
        anchors.sort_by(|&j, &k| {
            b.actors()[j]
                .block_capacity()
                .total_cmp(&b.actors()[k].block_capacity())
                .then_with(|| b.newest_order(j, k))
        });
        anchors.truncate(c.anchors);
        if !anchors.is_empty() {
            let mut tiles: Vec<_> = anchors.iter().map(|&j| b.actors()[j].tile()).collect();
            tiles.extend(a.content().get::<ExtraAnchor>().and_then(|t| t.0));
            pending.push((Kind::Sea(sea_area(tiles)), a.x, a.y));
        }
    }
    let from = a.position();
    let attack = a.attack() * c.cached_scale;
    for (kind, x, y) in pending {
        if matches!(kind, Kind::Sea(_)) {
            land(b, i, kind, (x, y), duration, attack);
            continue;
        }
        let speed = if matches!(kind, Kind::Tide(..)) {
            10.
        } else {
            simcore_model::projectile_flight::flight("projectile_chr_thorn2_s1").speed
        };
        let to = simcore_engine::engine::EnemyShotTarget::Point(x, y);
        b.projectile_from(i, from, to, speed, true, move |b, _, x, y| {
            land(b, i, kind.clone(), (x, y), duration, attack);
        });
    }
}

fn land(b: &mut Battle, i: usize, mut kind: Kind, (x, y): (f64, f64), duration: f64, attack: f64) {
    let state = b.actor_mut(i).content_mut().get_or_default::<Zones>();
    if let Kind::Guard(_, seq) | Kind::Tide(_, _, seq) = &mut kind {
        state.seq += 1;
        *seq = state.seq;
    }
    let tide = matches!(kind, Kind::Tide(..));
    let seq = state.seq;
    state.zones.push(Zone {
        kind,
        x,
        y,
        acc: Beat::default(),
        duration,
        elapsed: 0.,
        attack,
    });
    super::tier1::throw_alchemy_unit(b);
    b.after_effect(duration, false, super::tier1::end_alchemy_unit);
    if tide {
        tide_damage(b, i, seq);
    }
}

/// The sea spans the anchors' tiles as they stood on the cast and keeps that shape until it ends: a strip
/// between two anchors, a hull with every edge pushed outward for more, and nothing for a single one.
fn sea_area(mut tiles: Vec<Tile>) -> Vec<(f64, f64)> {
    // The strip's full width.
    const STRIP: f64 = 0.325 / 2.;
    const OFFSET: f64 = 0.325;
    tiles.sort_unstable();
    tiles.dedup();
    let mut hull: Vec<Tile> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        for &p in &tiles {
            while let [.., a, b] = hull[start..]
                && (b.1 - a.1) * (p.0 - a.0) - (b.0 - a.0) * (p.1 - a.1) >= 0
            {
                hull.pop();
            }
            hull.push(p);
        }
        // Each pass ends on the corner the other one starts from.
        hull.pop();
        if pass == 0 {
            tiles.reverse();
        }
    }
    let width = if hull.len() == 2 { STRIP } else { OFFSET };
    let corner = |n: usize| {
        let (r, c) = hull[n % hull.len()];
        (f64::from(c), f64::from(r))
    };
    (0..hull.len())
        .flat_map(|n| {
            let ((ax, ay), (bx, by)) = (corner(n), corner(n + 1));
            let len = hypot(bx - ax, by - ay);
            // The hull runs clockwise in (x, y), so its outside is on the left.
            let (nx, ny) = ((ay - by) / len * width, (bx - ax) / len * width);
            [(ax + nx, ay + ny), (bx + nx, by + ny)]
        })
        .collect()
}

// S2 creates a separate damage effect, which others do not replace, per
// enemy and alchemy unit. In this mode each entry draws its own delay.
fn tide_damage(b: &mut Battle, i: usize, seq: u32) {
    let dt = b.dt();
    let mut timers: Vec<(usize, Schedule)> = Vec::new();
    b.schedule_periodic(Cadence::delayed(dt), Some(i), move |b| {
        let a = &b.actors()[i];
        let Some(zone) = a.content().get::<Zones>().and_then(|state| {
            state
                .zones
                .iter()
                .find(|z| matches!(z.kind, Kind::Tide(_, _, id) if id == seq))
        }) else {
            return false;
        };
        let c = a.unit_config::<Thorn>().unwrap();
        let scale = zone.attack * c.arts[0];
        let radius = c.tide_radius(zone.elapsed);
        let inside: Vec<_> = tide_foes(b, zone.x, zone.y, radius)
            .filter(|&j| !b.actors()[j].is_flying())
            .collect();
        let now = b.time();
        timers.retain(|(j, _)| inside.contains(j));
        for j in inside {
            if !timers.iter().any(|&(target, _)| target == j) {
                timers.push((j, Cadence::new(1., First::After(b.rng_draw())).starting(now)));
            }
        }
        for (j, next) in &mut timers {
            if next.due(now) && b.actors()[*j].alive {
                damage(b, i, *j, scale, "alchemy");
            }
        }
        true
    });
}

fn damage(b: &mut Battle, i: usize, j: usize, amount: f64, tag: &'static str) {
    let mut d = DamageEvent::classified_sourceless(
        DamageType::Arts, amount, Some(i), Some(i),
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    d.is_skill = true;
    d.tags = vec!["skill", tag];
    b.deal_damage(j, d);
}

fn ramp([base, step, cap]: [f64; 3], n: f64) -> f64 {
    let val = base + step * n;
    if cap < base {
        cap.max(val)
    } else {
        cap.min(val)
    }
}

fn tick(b: &mut Battle, i: usize) {
    let mut state = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Zones>());
    zone_pulse(b, i, &mut state);
    b.actor_mut(i).content_mut().insert(state);
    let sp = b.actors()[i].unit_config::<Thorn>().unwrap().sp;
    let on = sp > 0. && b.actors()[i].alive && super::tier1::alchemy_unit_out(b);
    b.hold_stats(i, "thorn2:module", on.then(|| [(Attr::SpRecoveryFlat, sp)]));
}

fn zone_pulse(b: &mut Battle, i: usize, state: &mut Zones) {
    let dt = b.dt();
    if state.zones.is_empty() {
        return;
    }
    let c = b.actors()[i].unit_config::<Thorn>().unwrap().clone();
    let [r0, r1, c0, c1] = b.battlefield().rect.map(f64::from);
    let mut debuffs: Vec<(usize, f64)> = vec![];
    let mut burns = vec![];
    for z in &mut state.zones {
        z.elapsed += dt;
        // an ending zone, or one whose caster is gone for good, holds nobody
        let holds = z.elapsed < z.duration - 1e-9 && !b.actors()[i].is_removed();
        let held = |targets: &[usize]| if holds { targets.to_vec() } else { Vec::new() };
        match &z.kind {
            &Kind::Guard((r, col), seq) => {
                let targets: Vec<_> = allies(b, i)
                    .filter(|&j| {
                        let (tr, tc) = b.actors()[j].tile();
                        (tr - r).abs() <= 1 && (tc - col).abs() <= 1
                    })
                    .collect();
                let key = format!("thorn2:bastion:{}:{}", i + 1, seq);
                b.lease_on(&held(&targets), &key, i, c.def, || json!({"defFlat":c.def}));
                if z.acc.advance(dt, Cadence::delayed(1.)) {
                    let regen = z.attack * c.regen;
                    if regen > 0. {
                        for &j in &targets {
                            apply(
                                b,
                                j,
                                &format!("thorn2:guard:{}:{}", i + 1, seq),
                                1. + 2. * dt,
                                json!({"hpRegen":regen}),
                                Some(i),
                            );
                        }
                    }
                }
            }
            &Kind::Tide(dx, dy, seq) => {
                let travel = (c.travel - (z.elapsed - dt)).clamp(0., dt);
                z.x = (z.x + dx * travel).clamp(c0, c1);
                z.y = (z.y + dy * travel).clamp(r0, r1);
                let r = c.tide_radius(z.elapsed);
                let targets: Vec<_> = tide_foes(b, z.x, z.y, r)
                    .filter(|&j| !b.actors()[j].is_flying())
                    .collect();
                // Every alchemy unit holds its own instance on an enemy, so overlapping units multiply.
                let key = format!("thorn2:rot:{}:{}", i + 1, seq);
                b.lease_on(&held(&targets), &key, i, 1., || {
                    json!({"healingTakenMul":c.heal_taken,"hpRegenMul":c.regen_taken})
                });
                if z.acc.advance(dt, Cadence::delayed(1.)) {
                    for j in b.ally_targets_in_radius(i, (z.x, z.y), r) {
                        damage(b, i, j, z.attack * c.arts[0], "alchemy");
                    }
                    let regen = z.attack * c.regen;
                    if regen > 0. {
                        let targets: Vec<_> = allies(b, i)
                            .filter(|&j| {
                                let t = &b.actors()[j];
                                let (x, y) = (t.x - z.x, t.y - z.y);
                                x * x + y * y <= r * r + 1e-9
                            })
                            .collect();
                        for j in targets {
                            apply(
                                b,
                                j,
                                &format!("thorn2:{}:{}:regen", i + 1, seq),
                                1. + 2. * dt,
                                json!({"hpRegen":regen}),
                                Some(i),
                            );
                        }
                    }
                }
            }
            Kind::Sea(area) => {
                let n = c.steps.min(((z.elapsed - dt + 1e-9) / c.interval).floor());
                let targets: Vec<_> = b.actors().iter().enumerate()
                    .filter(|(_, a)| a.is_area_target() && !a.stealthed() && a.overlaps_polygon(area))
                    .map(|(j, _)| j)
                    .collect();
                for j in held(&targets) {
                    if let Some((_, old)) = debuffs.iter_mut().find(|(id, _)| *id == j) {
                        *old = old.max(n);
                    } else {
                        debuffs.push((j, n));
                    }
                }
                if z.acc.at_frame_start(dt, Cadence::immediate(c.interval)) {
                    burns.push((targets, z.attack * ramp(c.arts, n)));
                }
            }
        }
    }
    // all of them share one effect: of two seas on an enemy the one with the deeper ATK cut counts
    let ramps = [("atkMul", c.sea_atk), ("defMul", c.sea_def), ("resMul", c.sea_res)];
    let step = |j: usize| debuffs.iter().find(|&&(k, _)| k == j).map(|&(_, n)| n);
    let all = 0..b.actors().len();
    b.lease_strongest_by(
        all,
        "thorn2:sea",
        i,
        |_, j| step(j).map(|n| {
            // Ranked by its ATK.
            let depth = ramps.iter().map(|&(_, r)| ramp(r, n).abs()).sum();
            Grant::ranked(depth, ramp(c.sea_atk, n).abs())
        }),
        |_, j, _| {
            let n = step(j).unwrap();
            // All three scale the final value.
            ramps
                .into_iter()
                .map(|(k, r)| (k, ramp(r, n)))
                .filter(|(_, v)| *v != 0.)
                .map(|(k, v)| (k.to_owned(), json!(1. + v)))
                .collect::<Map<_, _>>()
                .into()
        },
    );
    for (targets, scale) in burns {
        for j in targets {
            if b.actors()[j].alive {
                damage(b, i, j, scale, "mySea");
            }
        }
    }
    state.zones.retain(|z| z.elapsed < z.duration - 1e-9);
}

pub(super) fn install(h: &mut Hooks) {
    // Each skill's zone lands with its projectile when the spell comes, and the target is taken then.
    // S2 falls back to a tile when there is no target.
    h.on_skill_spell.on(0, false, |b, i, k| start(b, i, &k.id));
}

fn install_timers(b: &mut Battle, i: usize) {
    if b.actors()[i].unit_config::<Thorn>().unwrap().extra_anchor {
        b.hooks_mut().on_deploy.on_owned(i, 0, false, deploy_anchor);
    }
    b.hold_aura_on(i, Watch::ANYONE, move |b| vision(b, i));
    b.hold_aura(i, move |b| tick(b, i));
}
