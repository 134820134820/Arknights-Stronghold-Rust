use simcore_engine::engine::{Beat, Cadence, First};
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Attr, Battle, Buff, DamageEvent, Flag, RadiusOrder, UnitImpact,
    hooks::Hooks,
};
use simcore_model::{combat::StatusImmunity, grid::rotate_offset, math::hypot};
use std::collections::HashMap;

const S1: &str = "skchr_clemnt_1";
const S2: &str = "skchr_clemnt_2";
const S3: &str = "skchr_clemnt_3";
const CAST: &str = "clemnt:cast";
const CABIN_SPEED: f64 = 2.;
const CABIN_DISTANCE: i32 = 3;
const CATCH_HALF: f64 = 0.55;
const VORTEX_RADIUS: f64 = 1.5;
const SPLASH_RADIUS: f64 = 1.1;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Clemnt {
    rider: f64,
    normal_chance: f64,
    lowered_defense_chance: f64,
    critical_scale: f64,
    resistance: f64,
    sea_resistance: f64,
    bomb: Option<Bomb>,
    storm: Option<Storm>,
}

#[derive(Clone, Copy, Debug)]
struct Bomb {
    lock: f64,
    mark: f64,
    physical: f64,
    elemental: f64,
}

#[derive(Clone, Copy, Debug)]
struct Storm {
    mass: f64,
    capacity: usize,
    move_scale: f64,
    erosion: f64,
    vortex_damage: f64,
    splash_limit: usize,
    splash_scale: f64,
}

#[derive(Debug)]
struct Cabin {
    origin: (i32, i32),
    direction: (i32, i32),
    distance: f64,
    moved: f64,
    mass: f64,
    boarded: usize,
    passengers: Vec<usize>,
    /// Every enemy this cabin has hit; a cabin hits each enemy only once.
    hit: Vec<usize>,
    stopped: bool,
    pulse: Beat,
}

impl Cabin {
    fn position(&self) -> (f64, f64) {
        (
            f64::from(self.origin.1) + f64::from(self.direction.1) * self.moved,
            f64::from(self.origin.0) + f64::from(self.direction.0) * self.moved,
        )
    }
}

#[derive(Debug, Default)]
struct CabinState(Option<Cabin>);

#[derive(Debug, Default)]
struct Bombs {
    marks: Vec<(usize, f64)>,
    tiles: HashMap<(i32, i32), f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let val = |key, default| n(&raw["bb"], key, default);
    let third = skill.id == S3;
    let storm = (skill.id == S2).then(|| {
        push_mod(&mut skill.mods, "aspd", val("attack_speed", 0.));
        skill.range = grid(&raw["rangeGrid"]);
        skill.trigger_flying_in_skill_range = true;
        Storm {
            mass: val("attack@max_passenger_mass", 8.),
            capacity: val("attack@max_passenger_cnt", 15.) as usize,
            move_scale: 1. + val("attack@move_speed", -0.7),
            erosion: val("attack@water_element", 200.),
            vortex_damage: val("attack@physical_atk_scale", 0.),
            // The splash scale is the product of the two scales in the data.
            splash_scale: val("attack@aoe_atk_scale", 1.) * val("attack@splash_atk_scale", 1.),
            splash_limit: (val("attack@max_target", 5.) as usize).saturating_sub(1),
        }
    });
    skill.kind = match skill.id.as_str() {
        S2 => SkillKind::Duration,
        S3 => SkillKind::Ammo,
        _ => SkillKind::Instant,
    };
    skill.attack.enabled = true;
    skill.attack.attack_scale = Some(val(
        match skill.id.as_str() {
            S2 => "attack@aoe_atk_scale",
            S3 => "attack@atk_scale",
            _ => "atk_scale",
        },
        1.,
    ));
    let bomb = third.then(|| {
        skill.ammo = val("trigger_time", 10.) as usize;
        skill.range = grid(&raw["rangeGrid"]);
        skill.max_targets = Some(val("attack@max_target", 3.) as usize);
        Bomb {
            lock: val("projectile_life_time", 5.),
            mark: val("ep_break_duration", 1.),
            physical: val("s3_atk_scale", 0.),
            elemental: val("ep_damage_scale", 0.),
        }
    });
    let t1 = &d["namedTalents"][0]["bb"];
    let t2 = &d["namedTalents"][1]["bb"];
    unit.kit_config = Some(std::sync::Arc::new(Clemnt {
        rider: val(
            if third {
                "attack@ep_damage_ratio"
            } else {
                "ep_damage_ratio"
            },
            0.,
        ),
        normal_chance: n(t1, "prob_normal", 0.),
        lowered_defense_chance: n(t1, "prob_special", 0.),
        critical_scale: n(t1, "t1_atk_scale", 1.),
        resistance: n(t2, "damage_resistance_normal", 0.),
        sea_resistance: n(t2, "damage_resistance_seamonster", 0.),
        bomb,
        storm,
    }));
    Ok(())
}

fn rider(b: &mut Battle, i: usize, j: usize, impact: UnitImpact) {
    let Some(c) = b.actors()[i]
        .unit_config::<Clemnt>()
        .filter(|c| impact.is_skill() && c.rider > 0.)
    else {
        return;
    };
    let target = &b.actors()[j];
    if impact.main_damage_dealt > 0. && target.alive && target.hp() > 0. {
        let mut d = DamageEvent::classified(
            Some(i),
            DamageType::Element,
            impact.main_damage_dealt * c.rider,
            DamagePath::NotApplicable,
            AttackType::None,
        );
        d.element = Some("erosion");
        d.is_skill = true;
        d.tags = vec!["skill", "clemnt:rider"];
        b.deal_damage(j, d);
    }
}

fn damage_talents(b: &mut Battle, j: usize, hit: &mut DamageEvent) {
    let Some(i) = hit.source else { return };
    let actors = b.actors();
    let (source, target) = (&actors[i], &actors[j]);
    if let Some(c) = source.unit_config::<Clemnt>()
        && hit.kind == DamageType::Phys
        && target.is_enemy()
    {
        let chance = if target.defense() < target.base_defenses().0 {
            c.lowered_defense_chance
        } else {
            c.normal_chance
        };
        let scale = c.critical_scale;
        if b.rng_draw() < chance {
            hit.amount *= scale;
        }
    }

    let (source, target) = (&b.actors()[i], &b.actors()[j]);
    if let Some(c) = target.unit_config::<Clemnt>()
        && matches!(hit.kind, DamageType::Phys | DamageType::Arts)
    {
        let (r, col) = target.tile();
        let (sr, sc) = source.tile();
        let (dr, dc) = rotate_offset((0, 1), target.direction());
        let forward = (sr - r) * dr + (sc - col) * dc;
        if source.blocker == Some(j) || forward >= 0 {
            let sea = source
                .enemy_definition()
                .is_some_and(|e| e.tags.iter().any(|tag| tag == "seamonster"));
            hit.multiplier *= 1. - if sea { c.sea_resistance } else { c.resistance };
        }
    }
}

fn ground_target(b: &Battle, i: usize, j: usize) -> bool {
    let a = &b.actors()[j];
    a.is_enemy() && !a.is_flying() && !a.flag(Flag::Sleep) && b.can_target_with_profile(i, j)
}

// S2: splash around each skill hit. Ties follow enemy creation order.
fn storm_splash(b: &mut Battle, i: usize, j: usize, impact: UnitImpact) {
    let Some(storm) = b.actors()[i].unit_config::<Clemnt>().and_then(|c| c.storm) else {
        return;
    };
    if !impact.is_skill() {
        return;
    }
    let (x, y) = b.actors()[j].position();
    // Reserve a slot for the struck enemy. Choose the remaining ground targets by hatred.
    let mut targets = b.ordered_overlapping_foes((x, y), SPLASH_RADIUS, &[j], RadiusOrder::Nearest);
    targets.retain(|&target| !b.actors()[target].is_flying());
    targets.sort_by(|&p, &q| b.enemy_hatred(q).total_cmp(&b.enemy_hatred(p)).then(p.cmp(&q)));
    for target in targets.into_iter().take(storm.splash_limit) {
        let actor = &b.actors()[i];
        let mut hit = b.unit_attack(i).damage(
            DamageType::Phys,
            actor.attack() * actor.mul(Attr::AtkScaleMul) * storm.splash_scale,
            DamagePath::Melee,
            AttackType::Splash,
        );
        hit.off_target = true;
        hit.is_skill = true;
        hit.tags = vec!["skill", "clemnt:splash"];
        b.deal_damage(target, hit);
    }
}

// The buff key contains the caster, which keeps simultaneous casts by several operators apart.
fn free_passengers(b: &mut Battle, i: usize, cabin: &mut Cabin) {
    let key = format!("clemnt:carry:{}", i + 1);
    for enemy in cabin.passengers.drain(..) {
        b.actor_mut(enemy).remove(&key);
    }
    b.actor_mut(i).remove(CAST);
}

// The next tick starts the vortex's pulse clock.
fn finish_cabin(b: &mut Battle, i: usize, cabin: &mut Cabin) {
    cabin.stopped = true;
    cabin.pulse.reset();
    free_passengers(b, i, cabin);
}

// Sends the cabin along the facing. Its path ends at the first impassable or high-ground tile.
fn start_cabin(b: &mut Battle, i: usize, storm: Storm) {
    let actor = &b.actors()[i];
    let origin = actor.tile();
    let direction = rotate_offset((0, 1), actor.direction());
    let distance = (1..=CABIN_DISTANCE + 1)
        .find(|&step| {
            let tile = (origin.0 + direction.0 * step, origin.1 + direction.1 * step);
            !b.battlefield().ground_passable(tile) || b.battlefield().terrain_high(tile)
        })
        .map_or(f64::from(CABIN_DISTANCE), |step| {
            (f64::from(step) - 0.5 - 0.4).clamp(0., f64::from(CABIN_DISTANCE))
        });
    let mut cabin = Cabin {
        origin,
        direction,
        distance,
        moved: 0.,
        mass: storm.mass,
        boarded: 0,
        passengers: Vec::new(),
        hit: Vec::new(),
        stopped: false,
        pulse: Beat::default(),
    };
    let mut buff = Buff::new(CAST, Value::Null);
    buff.left = 10.;
    buff.flags = json!({"disarm":true});
    b.actor_mut(i).put(buff);
    if distance <= 1e-9 {
        finish_cabin(b, i, &mut cabin);
    }
    b.actor_mut(i).content_mut().insert(CabinState(Some(cabin)));
}

// The cabin catches enemies in a 1.1 x 1.1 box centred on it, in every direction.
fn touches(actor: &Actor, x: f64, y: f64) -> bool {
    actor.overlaps_box(x, y, CATCH_HALF, CATCH_HALF)
}

// Giant bosses never board, whatever their weight. They are exactly the enemies with a hit area of their own.
fn giant(actor: &Actor) -> bool {
    actor.enemy_shape().is_some()
}

// Boarding and ejection use the same strict ground path check.
fn tick_cabin(b: &mut Battle, i: usize, skill: &SkillContent) {
    let dt = b.dt();
    if skill.id != S2 || !b.actors()[i].alive || b.actors()[i].hidden {
        return;
    }
    let Some(storm) = b.actors()[i].unit_config::<Clemnt>().and_then(|c| c.storm) else {
        return;
    };
    let Some(mut cabin) = b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<CabinState>()
        .0
        .take()
    else {
        return;
    };
    if !cabin.stopped {
        cabin.moved = (cabin.moved + CABIN_SPEED * dt).min(cabin.distance);
        let (x, y) = cabin.position();
        let tile = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        let key = format!("clemnt:carry:{}", i + 1);
        // A boarding unit only adds its mass and count; a passenger that leaves early gives neither back.
        for slot in (0..cabin.passengers.len()).rev() {
            let enemy = cabin.passengers[slot];
            let actor = &b.actors()[enemy];
            if !actor.alive
                || actor.hidden
                || actor.flag(Flag::SelfBound)
                || actor.enemy_immune(StatusImmunity::Teleport)
                || !b.battlefield().ground_reachable(actor.tile(), tile)
            {
                cabin.passengers.remove(slot);
                b.actor_mut(enemy).remove(&key);
            }
        }
        for enemy in 0..b.actors().len() {
            if cabin.boarded >= storm.capacity {
                break;
            }
            let actor = &b.actors()[enemy];
            // The cabin hits ground enemies that can be targeted; sleepers and passengers of another cabin cannot.
            // An enemy that passes is hit once by this cabin, whether or not it then boards.
            if !actor.is_enemy()
                || !actor.alive
                || actor.hidden
                || actor.is_flying()
                || actor.flag(Flag::Untargetable)
                || actor.flag(Flag::Invulnerable)
                || actor.flag(Flag::Sleep)
                || actor.stealthed()
                || cabin.hit.contains(&enemy)
                || !touches(actor, x, y)
            {
                continue;
            }
            cabin.hit.push(enemy);
            if giant(actor)
                || actor.flag(Flag::SelfBound)
                || actor.enemy_immune(StatusImmunity::Teleport)
                || actor.mass() > cabin.mass + 1e-9
                || !b.battlefield().ground_reachable(actor.tile(), tile)
            {
                continue;
            }
            cabin.mass -= actor.mass();
            cabin.boarded += 1;
            cabin.passengers.push(enemy);
            b.release(enemy);
            // A passenger cannot act, cannot be blocked and is invulnerable. No selector picks it, not even those
            // that reach sleepers (莫菲丝, 卡尔顿, 缇缇, 瑕光).
            let mut buff = Buff::new(&key, Value::Null);
            buff.flags =
                json!({"stun":true,"unblockable":true,"invulnerable":true,"untargetable":true});
            buff.source = Some(i);
            b.actor_mut(enemy).put(buff);
        }
        // A passenger is moved onto the cabin only once it lags behind it, (passenger - cabin) . direction < 0.
        // One still ahead of the cabin stays put until the cabin passes it.
        let (dx, dy) = (f64::from(cabin.direction.1), f64::from(cabin.direction.0));
        for &enemy in &cabin.passengers {
            let actor = b.actor_mut(enemy);
            if actor.buffs().iter().any(|buff| buff.key == key) {
                let (ex, ey) = actor.position();
                if (ex - x) * dx + (ey - y) * dy < 0. {
                    actor.step_toward((x, y), hypot(x - ex, y - ey));
                }
                actor.clear_route();
            }
        }
        if cabin.moved >= cabin.distance - 1e-9 {
            finish_cabin(b, i, &mut cabin);
        }
    } else {
        let mut foes =
            b.ordered_overlapping_foes(cabin.position(), VORTEX_RADIUS, &[], RadiusOrder::Nearest);
        foes.sort_unstable();
        if cabin.pulse.advance(dt, Cadence::new(1., First::After(1. + 10. * dt))) {
            for enemy in foes {
                let mut hit = DamageEvent::classified(
                    Some(i), DamageType::Element, storm.erosion,
                    DamagePath::NotApplicable,
                    AttackType::None,
                );
                hit.tags = vec!["skill", "dot", "clemnt:vortex:erosion"];
                hit.element = Some("erosion");
                hit.is_skill = true;
                hit.can_dodge = false;
                b.deal_damage(enemy, hit);
                if b.actors()[enemy].alive && b.actors()[enemy].hp() > 0. {
                    let amount = b.actors()[i].attack() * storm.vortex_damage;
                    let mut hit = DamageEvent::classified(
                        Some(i), DamageType::Phys, amount,
                        DamagePath::NotApplicable,
                        AttackType::Normal,
                    );
                    hit.tags = vec!["skill", "dot", "clemnt:vortex"];
                    hit.is_skill = true;
                    b.deal_damage(enemy, hit);
                }
            }
        }
    }
    if b.actors()[i].active {
        b.actor_mut(i).content_mut().insert(CabinState(Some(cabin)));
    }
}

/// The stopped cabin's vortex slows the enemies on it.
fn hold_vortex(b: &mut Battle, i: usize, scale: f64) {
    let a = &b.actors()[i];
    let at = a
        .content()
        .get::<CabinState>()
        .and_then(|s| s.0.as_ref())
        .filter(|cabin| a.alive && a.active && cabin.stopped)
        .map(|cabin| cabin.position());
    let foes = at.map_or_else(Vec::new, |at| {
        b.ordered_overlapping_foes(at, VORTEX_RADIUS, &[], RadiusOrder::Nearest)
    });
    let key = format!("clemnt:vortex:{}", i + 1);
    b.lease_on(&foes, &key, i, scale, || json!({"moveMul":scale}));
}

fn bombard(b: &mut Battle, i: usize, (r, c): (i32, i32), cfg: Bomb) {
    // The tiles and ATK are fixed at launch. The battle cannot end before all three shots have landed.
    let keys =
        [(r, c), (r + 1, c), (r - 1, c), (r, c + 1), (r, c - 1)].map(|(r, c)| (r * 21 + c) as u16);
    let period = 1. + b.dt();
    for shot in 1..=3 {
        b.after_bound_projectile("projectile_chr_clemnt_s3", i, f64::from(shot) * period, true, move |b| {
            let atk = b.actors()[i].attack();
            for j in 0.. {
                if j >= b.actors().len() {
                    break;
                }
                if !ground_target(b, i, j) || !b.body_in_keys(j, &keys) {
                    continue;
                }
                for (kind, amount, path) in [
                    (DamageType::Phys, atk * cfg.physical, DamagePath::Melee),
                    (DamageType::Elemental, atk * cfg.elemental, DamagePath::NotApplicable),
                ] {
                    if !b.actors()[j].alive || b.actors()[j].hp() <= 0. {
                        break;
                    }
                    let mut event = DamageEvent::classified(
                        Some(i), kind, amount,
                        path,
                        AttackType::Normal,
                    );
                    event.is_skill = true;
                    event.element = (kind == DamageType::Elemental).then_some("erosion");
                    event.tags = vec!["skill", "clemnt:bomb"];
                    b.deal_damage(j, event);
                }
            }
        });
    }
}

fn tick_bombs(b: &mut Battle, i: usize, skill: &SkillContent) {
    let actor = &b.actors()[i];
    let Some(cfg) = actor.unit_config::<Clemnt>().and_then(|c| c.bomb) else {
        return;
    };
    if !actor.alive || actor.hidden || actor.flag(Flag::Stun) || actor.skill_rounds() == 0 {
        return;
    }
    let (x, y) = actor.position();
    let now = b.time();
    let mut state = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Bombs>());
    state.marks.retain(|&(j, end)| {
        let a = &b.actors()[j];
        end >= now - 1e-9 && a.alive && !a.hidden
    });
    let next = state
        .marks
        .iter()
        .enumerate()
        .filter(|&(_, &(j, _))| {
            ground_target(b, i, j)
                && state
                    .tiles
                    .get(&b.actors()[j].tile())
                    .is_none_or(|&end| end <= now)
        })
        .min_by(|&(_, &(a, _)), &(_, &(z, _))| {
            let dist = |j: usize| {
                let (ex, ey) = b.actors()[j].position();
                let (dx, dy) = (ex - x, ey - y);
                dx * dx + dy * dy
            };
            dist(a).total_cmp(&dist(z)).then(a.cmp(&z))
        })
        .map(|(index, &(j, _))| (index, b.actors()[j].tile()));
    if let Some((index, tile)) = next {
        state.marks.remove(index);
        state.tiles.insert(tile, now + cfg.lock);
    }
    b.actor_mut(i).content_mut().insert(state);
    if let Some((_, tile)) = next {
        bombard(b, i, tile, cfg);
        if b.spend_skill_ammo(i, 1, Some(skill)) {
            // The rocket has no clip and no cooldown: its cast ends the frame after the launch.
            b.close_after_last_round(i, 1);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(storm) = b.actors()[i].unit_config::<Clemnt>().and_then(|c| c.storm) {
            b.hold_aura(i, move |b| hold_vortex(b, i, storm.move_scale));
        }
    });
    h.on_damage_hit.either_kit::<Clemnt>(0, false, damage_talents);
    h.on_main_attack_hit.on(0, false, rider);
    h.on_main_attack_hit.on(0, false, storm_splash);
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S2
            && let Some(storm) = b.actors()[i].unit_config::<Clemnt>().and_then(|c| c.storm)
        {
            start_cabin(b, i, storm);
        }
    });
    h.on_before_attack.on(0, false, |b, i, _, skill, profile| {
        if skill
            && b.actors()[i]
                .unit_config::<Clemnt>()
                .is_some_and(|c| c.bomb.is_some())
        {
            profile.preserve_ammo = true;
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S3 {
            b.actor_mut(i).content_mut().insert(Bombs::default());
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(mut cabin) = b
            .actor_mut(i)
            .content_mut()
            .get_mut::<CabinState>()
            .and_then(|state| state.0.take())
        {
            free_passengers(b, i, &mut cabin);
        }
        if let Some(state) = b.actor_mut(i).content_mut().get_mut::<Bombs>() {
            *state = Bombs::default();
        }
    });
    h.on_skill_tick.on_kit::<Clemnt>(tick_bombs);
    h.on_skill_tick.on_kit::<Clemnt>(tick_cabin);
    h.on_element_burst.on(0, false, |b, _, _, target, element| {
        if element != "erosion" {
            return;
        }
        let now = b.time();
        for i in b.ally_indices().collect::<Vec<_>>() {
            let actor = &b.actors()[i];
            let Some(cfg) = actor.unit_config::<Clemnt>().and_then(|c| c.bomb) else {
                continue;
            };
            if !actor.active || !actor.alive || actor.hidden || !ground_target(b, i, target) {
                continue;
            }
            let marks = &mut b.actor_mut(i).content_mut().get_or_default::<Bombs>().marks;
            if let Some(entry) = marks.iter_mut().find(|entry| entry.0 == target) {
                entry.1 = now + cfg.mark;
            } else {
                marks.push((target, now + cfg.mark));
            }
        }
    });
}
