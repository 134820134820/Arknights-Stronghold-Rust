use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackPath, AttackType, Battle, Buff, Calculation, CLIP_FRAME, DamageEvent, Flag, HealOptions,
    InjuryReaction, InjurySettled, SkillActivation, TileCoverage,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    rc::Rc,
};

const S1: &str = "skchr_oxi_1";
const S2: &str = "skchr_oxi_2";
const S3: &str = "skchr_oxi_3";
const GUARD: &str = "skill:oxi:guard";
const WINDOW: &str = "skill:oxi:guardWindow";
const STACK: &str = "skill:oxi:stack";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Tallulah {
    fear: Option<f64>,
    window: f64,
    shelter: f64,
    shelter_duration: f64,
    remaining_damage: f64,
    stacks: usize,
    stack_duration: f64,
    atk: f64,
    def: f64,
    attack_scale: f64,
    retaliation: f64,
    heal: f64,
    gauge: f64,
    rage_step: f64,
    rage_max: f64,
    rage_interval: f64,
    rage_idle: f64,
    field_duration: f64,
    field_interval: f64,
    field_scale: f64,
    field_max: usize,
    heatwave: Option<Heatwave>,
}

#[derive(Debug)]
struct Rage {
    stacks: f64,
    idle_until: f64,
    next: f64,
}

#[derive(Clone, Copy, Debug)]
struct Trail {
    target: usize,
    tile: (i32, i32),
    next: f64,
    expires: f64,
}

#[derive(Debug, Default)]
struct Footprints {
    tiles: Vec<((i32, i32), f64)>,
    trails: Vec<Trail>,
    burns: BTreeMap<usize, (f64, f64)>,
}

#[derive(Debug, Clone, Copy)]
struct Heatwave {
    width: [i32; 2],
    interval: [f64; 2],
    delay: f64,
    speed: f64,
    reach: f64,
    exit: f64,
    radius: f64,
    scale: f64,
    repeat: f64,
}

#[derive(Debug)]
struct Rain {
    tick: usize,
    next: usize,
    half: usize,
    total: usize,
    holds_slot: bool,
}

#[derive(Debug)]
struct Wave {
    atk: f64,
    hit: HashSet<usize>,
}

#[derive(Debug)]
struct Cinder {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    left: f64,
    age: f64,
    wait: f64,
    wave: Rc<RefCell<Wave>>,
}

#[derive(Debug, Default)]
struct Cinders(Vec<Cinder>);

// The full band is shifted into the map before its width is clipped.
fn volley(b: &mut Battle, i: usize, c: Heatwave, mode: usize) {
    if b.actors().iter().enumerate().any(|(j, a)| {
        j != i && a.alive && a.active && a.content().get::<Rain>().is_some_and(|r| r.holds_slot)
    }) {
        return;
    }
    if let Some(rain) = b.actor_mut(i).content_mut().get_mut::<Rain>() {
        rain.holds_slot = true;
    }
    let a = &b.actors()[i];
    if !a.can_act() {
        return;
    }
    let [r0, r1, c0, c1] = b.battlefield().rect;
    let (r, col) = a.tile();
    let across = matches!(a.dir.as_str(), "LEFT" | "RIGHT");
    let sign = if matches!(a.dir.as_str(), "LEFT" | "DOWN") {
        -1
    } else {
        1
    };
    let (lo, hi, mine, back, edge, at) = if across {
        (r0, r1, r, c0, c1, col)
    } else {
        (c0, c1, col, r0, r1, r)
    };
    let width = (2 * c.width[mode]).min(hi - lo);
    let first = (mine - c.width[mode]).clamp(lo, hi - width);
    // Search up to 11 tiles behind the caster.
    let (from, edge) = if sign > 0 {
        (back.max(at - 11), edge)
    } else {
        (edge.min(at + 11), back)
    };
    let sign = f64::from(sign);
    let from = f64::from(from);
    let left = (f64::from(edge) + sign * c.exit - from).abs();
    let wave = Rc::new(RefCell::new(Wave {
        atk: a.attack(),
        hit: HashSet::new(),
    }));
    for lane in first..=first + width {
        let lane = f64::from(lane);
        let (x, y, dx, dy) = if across {
            (from, lane, sign, 0.)
        } else {
            (lane, from, 0., sign)
        };
        let wait = if c.delay > 0. {
            b.rng_draw() * c.delay
        } else {
            0.
        };
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Cinders>()
            .0
            .push(Cinder {
                x,
                y,
                dx,
                dy,
                left,
                age: 0.,
                wait,
                wave: Rc::clone(&wave),
            });
    }
}

fn explode(b: &mut Battle, i: usize, c: Heatwave, shot: &Cinder, target: usize) {
    let (x, y) = b.actors()[target].position();
    let foes = b
        .foes_in_radius((x, y), c.radius)
        .into_iter()
        .filter(|&j| j != target && !b.actors()[j].flag(Flag::Sleep))
        .collect::<Vec<_>>();
    for j in std::iter::once(target).chain(foes) {
        if !b.actors()[j].alive {
            continue;
        }
        let wave = shot.wave.borrow();
        let amount = wave.atk * c.scale * if wave.hit.contains(&j) { c.repeat } else { 1. };
        drop(wave);
        let burst = b.actors()[j].in_burn_burst();
        let mut hit = DamageEvent::new(
            Some(i),
            if burst {
                DamageType::Elemental
            } else {
                DamageType::Arts
            },
            amount,
        );
        if burst {
            hit.element = Some("burn");
        }
        hit.is_skill = true;
        hit.path = Some(AttackPath::Ranged);
        hit.calculation = Calculation::Precomputed;
        hit.tags = vec!["skill", "oxi:heatwave"];
        b.deal_damage(j, hit);
        shot.wave.borrow_mut().hit.insert(j);
    }
}

fn fly_cinders(b: &mut Battle, i: usize, c: Heatwave) {
    let dt = b.dt();
    let Some(shots) = b.actor_mut(i).content_mut().get_mut::<Cinders>() else {
        return;
    };
    let mut shots = std::mem::take(&mut shots.0);
    shots.retain_mut(|shot| {
        if shot.wait > 0. {
            shot.wait -= dt;
            return true;
        }
        let step = (c.speed * dt).min(shot.left);
        shot.x += shot.dx * step;
        shot.y += shot.dy * step;
        shot.left -= step;
        shot.age += dt;
        let candidates = b
            .foes_in_collider_radius((shot.x, shot.y), c.reach)
            .into_iter()
            .filter(|&j| !b.actors()[j].flag(Flag::Sleep))
            .map(|j| (j, b.actors()[j].body_distance(shot.x, shot.y)));
        let target = nearest_by_distance(candidates);
        if let Some(j) = target {
            explode(b, i, c, shot, j);
            return false;
        }
        shot.left > 1e-9 && shot.age < 25. - 1e-9 // Lifetime of the S3 heat wave.
    });
    b.actor_mut(i).content_mut().get_or_default::<Cinders>().0 = shots;
}

pub(super) fn configure(
    unit: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &data["skill"]["bb"];
    let t0 = &data["namedTalents"][0]["bb"];
    let t1 = &data["namedTalents"][1]["bb"];
    unit.profile.damage = DamageType::Arts; // talent: normal attacks deal arts damage
    let fear = if skill.id == S1 {
        // The S1 cast lasts 37 frames; the hit has its own, earlier timing.
        skill.cast.as_mut().map_err(|e| e.clone())?.hold =
            simcore_model::unit_content::CastHold::Time(Some(37. * CLIP_FRAME));
        skill.kind = SkillKind::Instant;
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        Some(n(bb, "fear", 0.))
    } else {
        None
    };
    let heatwave = if skill.id == S3 {
        skill.kind = SkillKind::Duration;
        skill.attack.no_attack = true;
        attack_bonus(skill, bb);
        let width = |key| n(bb, key, 0.).floor().max(0.) as i32;
        Some(Heatwave {
            width: [width("normal_half_width"), width("overload_half_width")],
            interval: [n(bb, "normal_interval", 0.), n(bb, "overload_interval", 0.)],
            delay: n(bb, "random_birth_delay", 0.),
            speed: n(bb, "wave_speed", 0.),
            reach: n(bb, "projectile_range", 0.),
            exit: n(bb, "wave_exit_distance", 0.),
            radius: n(bb, "range_radius", 0.),
            scale: n(bb, "heatwave_atk_scale", 0.),
            repeat: n(bb, "same_wave_repeat_damage_scale", 1.),
        })
    } else if skill.id == S2 {
        unit.talents.push(Talent::Permanent {
            key: GUARD.into(),
            mods: Vec::new(),
        });
        skill.kind = SkillKind::Charges;
        skill.rule = SkillTrigger::Never;
        skill.attack.enabled = false;
        skill.manual = false; // opened by the guard, never by hand
        None
    } else {
        None
    };
    let rage_step = n(t0, "arcane_step", 0.);
    unit.kit_config = Some(std::sync::Arc::new(Tallulah {
        fear,
        window: n(bb, "skill_duration", 0.),
        shelter: n(bb, "damage_resistance", 0.),
        shelter_duration: n(bb, "shelter_hold_duration", 0.),
        remaining_damage: n(bb, "damage_remaining_scale", 1.),
        stacks: n(bb, "max_stack_cnt", 1.).floor().max(1.) as usize,
        stack_duration: n(bb, "stack_duration", 0.),
        atk: n(bb, "atk", 0.),
        def: n(bb, "def", 0.),
        attack_scale: n(bb, "attack@buffed_attack_atk_scale", 1.),
        retaliation: n(bb, "retaliate_atk_scale", 1.),
        heal: n(bb, "heal_ratio", 0.),
        gauge: n(t0, "ep_damage_ratio", 0.),
        rage_step,
        rage_max: if rage_step > 0. {
            (n(t0, "arcane_max", 0.) / rage_step).abs().round()
        } else {
            0.
        },
        rage_interval: n(t0, "arcane_step_interval", 0.),
        rage_idle: n(t0, "arcane_idle_delay", 0.),
        field_duration: n(t1, "field_duration", 0.),
        field_interval: n(t1, "field_interval", 0.),
        field_scale: n(t1, "field_atk_scale", 0.),
        field_max: n(t1, "max_count", 0.).floor().max(0.) as usize,
        heatwave,
    }));
    Ok(())
}

fn up(a: &Actor) -> bool {
    a.alive && !a.hidden
}

// Each expiry sheds one layer and restarts the same duration.
fn set_stack(b: &mut Battle, i: usize, layers: usize, c: Tallulah) {
    if layers == 0 || c.stack_duration <= 0. {
        b.actor_mut(i).remove(STACK);
        return;
    }
    let mut buff = Buff::new(STACK, json!({"atkPct":c.atk,"defPct":c.def}));
    buff.left = c.stack_duration;
    buff.stacks = layers;
    buff.on_expire = Some(|b, i, buff| {
        if b.actors()[i].alive
            && buff.stacks > 1
            && let Some(c) = b.actors()[i].unit_config::<Tallulah>().copied()
        {
            set_stack(b, i, buff.stacks - 1, c);
        }
    });
    b.actor_mut(i).put(buff);
}

/// Whole frames of `seconds`, at least one.
fn frames(dt: f64, seconds: f64) -> usize {
    (seconds / dt).round().max(1.) as usize
}

// Full protection for `shelter_duration`, then an even decrease every tick until the window ends.
fn shelter(b: &mut Battle, i: usize, c: Tallulah) {
    let dt = b.dt();
    let total = (c.window / dt).round() as usize;
    if total == 0 || c.shelter <= 0. {
        return;
    }
    let hold = ((c.shelter_duration / dt).round() as usize).min(total);
    let mut protect = |level: f64, tick: usize| {
        b.apply_strongest(
            i,
            "protect",
            (tick as f64 + 0.5) * dt,
            level,
            json!({"physTakenMul":1.-level,"artsTakenMul":1.-level}),
            Some(i),
        );
    };
    protect(c.shelter, hold);
    for tick in hold + 1..total {
        protect(
            c.shelter * (total - tick) as f64 / (total - hold) as f64,
            tick,
        );
    }
}

fn retaliable(a: &Actor) -> bool {
    up(a) && a.is_enemy() && !a.flag(Flag::Untargetable) && !a.flag(Flag::Sleep)
}

// Centres on the source of the guarded hit if it is still valid when the cast fires, else on an enemy
// she blocks or a ground enemy in range.
fn retaliate(b: &mut Battle, i: usize) {
    let actor = &b.actors()[i];
    let Some(c) = actor
        .unit_config::<Tallulah>()
        .copied()
        .filter(|_| up(actor))
    else {
        return;
    };
    let centre = b
        .spell_targets(i)
        .first()
        .copied()
        .filter(|&j| retaliable(&b.actors()[j]))
        .or_else(|| {
            let eligible = |&j: &usize| retaliable(&b.actors()[j]) && !b.actors()[j].is_flying();
            let mut list: Vec<_> = b.actors()[i]
                .blocked_enemies()
                .iter()
                .copied()
                .filter(eligible)
                .collect();
            if list.is_empty() {
                list = b
                    .side_units_in_grid(i, None, Some(true), 0, false)
                    .into_iter()
                    .filter(eligible)
                    .collect();
            }
            b.sort_enemy_targets(i, &mut list, None);
            list.first().copied()
        });
    let Some(centre) = centre else { return };
    let (x, y) = b.actors()[centre].position();
    let amount = actor.attack() * c.retaliation;
    let others: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, enemy)| j != centre && retaliable(enemy) && enemy.overlaps_circle(x, y, 0.9)) // counter radius 0.9
        .map(|(j, _)| j)
        .collect();
    for j in std::iter::once(centre).chain(others) {
        if !b.actors()[j].alive {
            continue;
        }
        let mut event = DamageEvent::new(Some(i), DamageType::Arts, amount);
        event.is_skill = true;
        event.path = Some(AttackPath::Melee);
        event.tags = vec!["skill", "oxi:retaliate"];
        let dealt = b.deal_damage(j, event);
        if dealt > 0. && c.heal > 0. && up(&b.actors()[i]) {
            b.heal_with_options(i, i, dealt * c.heal, HealOptions::SELF);
        }
    }
}

// Physical, arts, true and elemental HP damage can trigger the guard. Exclude periodic damage, environmental
// damage and damage from allies. Dodged hits and hits with no identified source also count.
fn guard_ready(b: &Battle, i: usize, hit: &DamageEvent) -> bool {
    let a = &b.actors()[i];
    matches!(
        hit.kind,
        DamageType::Phys | DamageType::Arts | DamageType::True | DamageType::Elemental
    ) && hit.attack_type != AttackType::Buff
        && !hit.tags.contains(&"terrain")
        && hit
            .source
            .is_none_or(|src| b.actors()[src].is_enemy() != a.is_enemy())
        && b.auto_skill_ready(i)
        && !a.buffs().iter().any(|buff| buff.key == WINDOW)
}

fn guard(b: &mut Battle, i: usize, hit: &DamageEvent, damage: &mut f64) -> Option<InjurySettled> {
    let c = b.actors()[i].unit_config::<Tallulah>().copied()?;
    if !b.activate_ready_skill(i, SkillActivation::Explicit) {
        return None;
    }
    // the guarded hit's source is the ability's input target; it strikes on its spell
    b.set_spell_targets(i, hit.source.into_iter().collect());
    if matches!(hit.kind, DamageType::Phys | DamageType::Arts) {
        *damage *= c.remaining_damage;
    }
    None
}

// Footprints use the tile of the position, rounding ties to even.
fn tile_of(a: &Actor) -> (i32, i32) {
    let (x, y) = a.position();
    (y.round_ties_even() as i32, x.round_ties_even() as i32)
}

// A new footprint needs a free slot and low ground.
fn lease(b: &mut Battle, i: usize, target: usize, c: Tallulah) {
    let key = tile_of(&b.actors()[target]);
    if !b.battlefield().ground_terrain(key) || !b.battlefield().terrain_low(key) {
        return;
    }
    let expires = b.time() + c.field_duration;
    let field = b.actor_mut(i).content_mut().get_or_default::<Footprints>();
    if let Some(held) = field.tiles.iter_mut().find(|(tile, _)| *tile == key) {
        held.1 = expires;
    } else if field.tiles.len() < c.field_max {
        field.tiles.push((key, expires));
    }
}

fn tick_field(b: &mut Battle, i: usize, c: Tallulah) {
    let Some(field) = b.actors()[i].content().get::<Footprints>() else {
        return;
    };
    if field.tiles.is_empty() && field.trails.is_empty() && field.burns.is_empty() {
        return;
    }
    if !up(&b.actors()[i]) {
        b.actor_mut(i).content_mut().insert(Footprints::default());
        return;
    }
    let now = b.time();
    let mut field = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Footprints>());
    field.tiles.retain(|&(_, end)| now < end - 1e-9);
    field
        .trails
        .retain(|trail| b.actors()[trail.target].alive && now < trail.expires - 1e-9);
    field
        .burns
        .retain(|&j, &mut (_, end)| b.actors()[j].alive && now < end - 1e-9);
    let mut renewals = Vec::new();
    for trail in &mut field.trails {
        let a = &b.actors()[trail.target];
        if a.hidden {
            continue;
        }
        let tile = tile_of(a);
        let moved = tile != trail.tile;
        trail.tile = tile;
        let mut due = 0;
        while now >= trail.next - 1e-9 && due < 8 {
            // At most 8 steps per tick.
            trail.next += c.field_interval;
            due += 1;
        }
        if moved || due != 0 {
            renewals.push(trail.target);
        }
    }
    b.actor_mut(i).content_mut().insert(field);
    for target in renewals {
        lease(b, i, target, c);
    }
    // Loop by index: a kill by a footprint can spawn new enemies, and they are visited too.
    for j in 0.. {
        let Some(a) = b.actors().get(j) else { break };
        if !a.is_enemy() || !up(a) || a.is_flying() {
            continue;
        }
        let Some(field) = b.actors()[i].content().get::<Footprints>() else {
            return;
        };
        let on = field
            .tiles
            .iter()
            .any(|&(tile, _)| a.body_tile_reach(tile) == 0);
        let can_damage =
            !a.flag(Flag::Untargetable) && !a.flag(Flag::Invulnerable) && !a.stealthed();
        let life = c.field_interval * 2.; // a burn outlasts one interval
        let field = b.actor_mut(i).content_mut().get_or_default::<Footprints>();
        if let Some(clock) = field.burns.get_mut(&j) {
            if now < clock.0 - 1e-9 {
                continue;
            }
            clock.0 += c.field_interval;
            if !on {
                continue;
            }
            clock.1 = now + life;
            if can_damage {
                let mut event = DamageEvent::new(
                    Some(i),
                    DamageType::Arts,
                    b.actors()[i].attack() * c.field_scale,
                );
                event.attack_type = AttackType::Buff;
                event.calculation = Calculation::Precomputed;
                event.tags = vec!["talent", "dot", "oxi:footprint"];
                b.deal_damage(j, event);
            }
        } else if on {
            field.burns.insert(j, (now + c.field_interval, now + life));
        }
    }
}

fn install_guard(b: &mut Battle, i: usize) {
    let Some(held) = b.actors()[i].buffs().iter().find(|buff| buff.key == GUARD) else {
        return;
    };
    let mut buff = Buff::new(GUARD, Value::Null);
    buff.seq = held.seq;
    buff.persist = true;
    buff.injury.priority = 1000; // before other reductions
    buff.injury.reaction = Some(InjuryReaction {
        ready: guard_ready,
        apply: guard,
    });
    b.actor_mut(i).put(buff);
}

pub(super) fn install(h: &mut Hooks) {
    // The persistent guard is in place before the first deployment.
    h.on_roster_setup.on(0, false, |b| {
        for i in 0..b.operator_count() {
            install_guard(b, i);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        if i >= b.operator_count() {
            install_guard(b, i);
        }
    });
    // Each deployment resets the rage clock and all footprints.
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Tallulah>().copied() else {
            return;
        };
        let now = b.time();
        b.actor_mut(i).content_mut().insert(Rage {
            stacks: 0.,
            idle_until: now + c.rage_idle,
            next: if c.rage_interval > 0. {
                now + c.rage_interval
            } else {
                f64::INFINITY
            },
        });
        b.actor_mut(i).content_mut().insert(Footprints::default());
    });
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Tallulah>().is_none() {
            return;
        }
        // A burn burst on an enemy leaves footprints for every deployed owner.
        b.hooks_mut()
            .on_element_burst
            .on_owned(i, 0, false, |b, _, _, target, element| {
                let Some(i) = b.hook_owner() else { return };
                if element != "burn" || !b.actors()[target].is_enemy() {
                    return;
                }
                let actor = &b.actors()[i];
                let Some(c) = actor
                    .unit_config::<Tallulah>()
                    .copied()
                    .filter(|c| up(actor) && c.field_duration > 0. && c.field_interval > 0.)
                else {
                    return;
                };
                let now = b.time();
                let trail = Trail {
                    target,
                    tile: tile_of(&b.actors()[target]),
                    next: now + c.field_interval,
                    expires: now + 5., // a trail lasts 5 s
                };
                let trails = &mut b
                    .actor_mut(i)
                    .content_mut()
                    .get_or_default::<Footprints>()
                    .trails;
                if let Some(existing) = trails.iter_mut().find(|trail| trail.target == target) {
                    *existing = trail;
                } else {
                    trails.push(trail);
                }
                lease(b, i, target, c);
            });
        // Rage grows at fixed points in time; the flame field advances in the same handler.
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, now| {
            let Some(i) = b.hook_owner() else { return };
            let Some(c) = b.actors()[i].unit_config::<Tallulah>().copied() else {
                return;
            };
            if up(&b.actors()[i])
                && let Some(rage) = b.actor_mut(i).content_mut().get_mut::<Rage>()
            {
                let mut steps = 0;
                while now >= rage.next - 1e-9 && steps < 8 {
                    // At most 8 steps per tick.
                    rage.next += c.rage_interval;
                    if now >= rage.idle_until - 1e-9 && rage.stacks < c.rage_max {
                        rage.stacks += 1.;
                    }
                    steps += 1;
                }
            }
            if c.field_duration > 0. && c.field_interval > 0. {
                tick_field(b, i, c);
            }
            if let Some(heatwave) = c.heatwave {
                fly_cinders(b, i, heatwave);
            }
        });
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let dt = b.dt();
        let Some(c) = b.actors()[i]
            .unit_config::<Tallulah>()
            .and_then(|c| c.heatwave)
        else {
            return;
        };
        b.actor_mut(i).content_mut().insert(Rain {
            tick: 0,
            next: frames(dt, c.interval[0]),
            half: (skill.duration / 2. / dt).round() as usize,
            total: (skill.duration / dt).round() as usize,
            holds_slot: false,
        });
        volley(b, i, c, 0);
    });
    h.on_skill_tick.on_kit::<Tallulah>(|b, i, _| {
        let dt = b.dt();
        let Some(c) = b.actors()[i]
            .unit_config::<Tallulah>()
            .and_then(|c| c.heatwave)
        else {
            return;
        };
        let Some(rain) = b.actor_mut(i).content_mut().get_mut::<Rain>() else {
            return;
        };
        rain.tick += 1;
        let mode = usize::from(rain.tick >= rain.half);
        if (rain.tick >= rain.next || rain.tick == rain.half) && rain.tick < rain.total {
            rain.next = rain.tick + frames(dt, c.interval[mode]);
            volley(b, i, c, mode);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(rain) = b.actor_mut(i).content_mut().get_mut::<Rain>() {
            rain.holds_slot = false; // Cinders remain in flight after this skill and deployment end.
        }
    });
    // S2 sets up its protection and adds a stack before the hit that opened it settles.
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != S2 {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Tallulah>().copied() else {
            return;
        };
        let mut buff = Buff::new(WINDOW, Value::Null);
        buff.left = c.window;
        b.actor_mut(i).put(buff);
        shelter(b, i, c);
        let current = b.actors()[i]
            .buffs()
            .iter()
            .find(|buff| buff.key == STACK)
            .map_or(0, |buff| buff.stacks);
        set_stack(b, i, (current + 1).min(c.stacks), c);
    });
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id == S2 && b.actors()[i].unit_config::<Tallulah>().is_some() {
            retaliate(b, i);
        }
    });
    // Her empowered attack takes up to her block count of targets, blocked enemies first.
    h.on_before_attack.on(0, false, |b, i, targets, skill, _| {
        let actor = &b.actors()[i];
        let Some(c) = actor.unit_config::<Tallulah>() else {
            return;
        };
        if skill {
            if c.fear.is_some()
                && let Some(main) = targets
                    .iter()
                    .copied()
                    .find(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
            {
                // S1 keeps the main target and adds the ground enemies on its tile.
                let (x, y) = b.actors()[main].position();
                let tile = (y.round_ties_even() as i32, x.round_ties_even() as i32);
                *targets = vec![main];
                targets.extend(
                    b.enemies_on_tiles(&[tile], TileCoverage::Occupied, false)
                        .into_iter()
                        .filter(|&j| j != main),
                );
            }
            return;
        }
        if !actor.buffs().iter().any(|f| f.key == STACK) {
            return;
        }
        let all = b.targets_filtered(i, false, false, true);
        if !all.is_empty() {
            *targets = all;
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, j, hit| {
        if hit.is_skill()
            && b.actors()[j].alive
            && b.actors()[j].is_enemy()
            && let Some(fear) = b.actors()[i].unit_config::<Tallulah>().and_then(|c| c.fear)
        {
            b.status(i, j, Status::Fear, fear);
        }
    });
    h.on_damage_hit.on(0, false, |b, _, hit| {
        let Some(source) = hit.source else { return };
        let actor = &b.actors()[source];
        if hit.is_attack
            && !hit.is_skill
            && let Some(c) = actor.unit_config::<Tallulah>()
            && actor.buffs().iter().any(|buff| buff.key == STACK)
        {
            hit.amount *= c.attack_scale;
        }
    });
    h.on_attack.on(0, false, |b, i, _, is_skill, _| {
        let Some(c) = b.actors()[i]
            .unit_config::<Tallulah>()
            .copied()
            .filter(|_| !is_skill)
        else {
            return;
        };
        let now = b.time();
        if let Some(rage) = b.actor_mut(i).content_mut().get_mut::<Rage>() {
            rage.stacks = (rage.stacks - 1.).max(0.); // each normal attack spends one rage stack
            rage.idle_until = now + c.rage_idle;
        }
    });
    h.on_damage_output.on(0, false, |b, _, hit, amount| {
        let Some(i) = hit.source else { return };
        let actor = &b.actors()[i];
        if up(actor)
            && matches!(hit.kind, DamageType::Arts | DamageType::Elemental)
            && let Some(c) = actor.unit_config::<Tallulah>()
            && let Some(rage) = actor.content().get::<Rage>()
        {
            *amount *= 1. + c.rage_step * rage.stacks;
        }
    });
    h.on_damage_taken.on(0, false, |b, j, hit, amount| {
        let Some(i) = hit.source else { return };
        let actor = &b.actors()[i];
        let enemy = &b.actors()[j];
        if hit.kind == DamageType::Arts
            && amount > 0.
            && up(actor)
            && enemy.is_enemy()
            && enemy.hp() > 0.
            && let Some(c) = actor.unit_config::<Tallulah>().filter(|c| c.gauge > 0.)
        {
            let mut gauge = DamageEvent::new(Some(i), DamageType::Element, amount * c.gauge);
            gauge.element = Some("burn");
            gauge.tags = vec!["talent", "oxi:burn"];
            b.deal_damage(j, gauge);
        }
    });
}
