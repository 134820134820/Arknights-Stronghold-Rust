use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, DT, DamageCancellation, DamageEvent, DeathReason, Flag, TileCoverage,
};
use simcore_model::grid::Tile;
use simcore_model::math::round_half_even;
use std::rc::Rc;

const S1: &str = "skchr_dminon_1";
const S2: &str = "skchr_dminon_2";
const S3: &str = "skchr_dminon_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const S2_ASPD: &str = "dminon:s2:aspd";
const NO_DODGE_PRIORITY: i32 = 400; // before any dodge roll
const COLLAPSE: &str = "dminon:collapse";
const SPREAD_TAG: &str = "dminon:spread";
const BOUNDARY_TAG: &str = "dminon:boundary";
const X5: [Tile; 5] = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)];
const GUARD_PERIOD: f64 = 0.15; // S3 aura refresh, s
const MODULE_PERIOD: f64 = 0.25; // module aura refresh, s

#[derive(Clone, Copy, Debug)]
struct Kingdom {
    skill: &'static str,
    sluggish: f64,
    second_aspd: f64,
    aspd_cut: f64,
    collapse: f64,
    boundary: f64,
    stun: f64,
    spread_cd: f64,
    spread_scale: f64,
    slow: f64,
}

#[derive(Debug)]
struct Field {
    extra: Vec<Tile>,
    next_spread: f64,
    cast: u32,
    s2_uses: u32,
    leave: Option<(u32, f64, Vec<Tile>)>,
}
impl Default for Field {
    fn default() -> Self {
        Self {
            extra: Vec::new(),
            next_spread: f64::NEG_INFINITY,
            cast: 0,
            s2_uses: 0,
            leave: None,
        }
    }
}

pub(super) fn configure(
    unit: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &data["skill"]["bb"];
    let t0 = &data["namedTalents"][0]["bb"];
    let t1 = &data["namedTalents"][1]["bb"];
    let id = match skill.id.as_str() {
        S1 => S1,
        S2 => S2,
        S3 => S3,
        _ => return Err(format!("unsupported 国度 skill {}", skill.id)),
    };
    if id != S1 {
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        skill.range = grid(&data["skill"]["rangeGrid"]);
    }
    if id != S2 {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    }
    // S2's first cast uses the normal finite clock; later casts keep it infinite.
    for talent in &mut unit.talents {
        if let Talent::Permanent { key, mods } = talent
            && key == "trait:stalker"
        {
            // His base stats already carry the trait's reduced taunt.
            mods.retain(|(attr, _)| attr != "taunt");
        }
    }
    unit.kit_config = Some(Rc::new(Kingdom {
        skill: id,
        sluggish: n(bb, "sluggish", 0.),
        second_aspd: n(bb, "attack_speed", 0.),
        aspd_cut: n(t0, "attack_speed", 0.).abs(),
        collapse: n(t0, "atk_scale", 0.),
        boundary: n(t1, "atk_scale", 0.),
        stun: n(t1, "stun", 0.),
        spread_cd: n(bb, "attack@cd", 0.5),
        spread_scale: n(bb, "attack@aoe_atk_scale", 0.),
        slow: n(&data["moduleTalents"], "move_speed", 0.),
    }));
    Ok(())
}

fn up(a: &Actor) -> bool {
    a.alive && !a.hidden
}

fn providers(b: &Battle) -> impl Iterator<Item = (usize, &Kingdom)> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| a.unit_config::<Kingdom>().filter(|_| up(a)).map(|c| (i, c)))
}

fn tiles(b: &Battle) -> Vec<Tile> {
    let mut tiles = Vec::new();
    for (unit, _) in providers(b) {
        for tile in b.range_tiles_of(unit) {
            if !tiles.contains(&tile) {
                tiles.push(tile);
            }
        }
    }
    tiles
}

// Reads current positions, so it is also right in the middle of enemy movement.
fn foes_now(b: &Battle, tiles: &[Tile], allow_flying: bool) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            (a.is_enemy()
                && up(a)
                && !a.flag(Flag::Untargetable)
                && !a.flag(Flag::Sleep)
                && !a.stealthed()
                && (allow_flying || !a.is_flying())
                && a.body_tiles().any(|tile| tiles.contains(&tile)))
            .then_some(i)
        })
        .collect()
}

fn strike(b: &mut Battle, source: usize, target: usize, amount: f64, tag: &'static str) {
    let skill = tag == SPREAD_TAG;
    let mut hit = DamageEvent::new(
        Some(source),
        if skill {
            DamageType::Phys
        } else {
            DamageType::Arts
        },
        amount,
    );
    hit.is_skill = skill;
    hit.tags = vec![if skill { "skill" } else { "talent" }, tag];
    b.deal_damage(target, hit);
}

fn cache_leave(b: &mut Battle, unit: usize) {
    let a = &b.actors()[unit];
    let cached = (a.deployment(), a.attack(), b.range_tiles_of(unit).collect());
    b.actor_mut(unit)
        .content_mut()
        .get_or_default::<Field>()
        .leave = Some(cached);
}

fn spread(b: &mut Battle, _: usize, buff: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let (Some(unit), Some(source)) = (buff.source, hit.source) else {
        return;
    };
    let source = &b.actors()[source];
    let actor = &b.actors()[unit];
    // Only walking enemies can trigger the spread.
    if !source.is_field_enemy()
        || !up(source)
        || source.is_flying()
        || !up(actor)
        || !actor.active
        || hit.tags.contains(&"hpLoss")
        || hit.kind == DamageType::Element
    {
        return;
    }
    let Some(c) = actor.unit_config::<Kingdom>().copied() else {
        return;
    };
    let (x, y) = source.position();
    let centre = (round_half_even(y) as i32, round_half_even(x) as i32);
    let footprint: Vec<_> = X5
        .into_iter()
        .map(|(r, c)| (centre.0 + r, centre.1 + c))
        .collect();
    let now = b.time();
    let field = b.actor_mut(unit).content_mut().get_or_default::<Field>();
    if now < field.next_spread - 1e-9 {
        return;
    }
    field.next_spread = now + c.spread_cd;
    let len = field.extra.len();
    for &tile in &footprint {
        if !field.extra.contains(&tile) {
            field.extra.push(tile);
        }
    }
    if len != field.extra.len() {
        let range = field.extra.clone();
        b.set_extra_range(unit, range);
    }
    if c.spread_scale > 0. {
        // The spread hits ground enemies only.
        for target in foes_now(b, &footprint, false) {
            strike(
                b,
                unit,
                target,
                b.actors()[unit].attack() * c.spread_scale,
                SPREAD_TAG,
            );
        }
    }
}

fn halt_key(unit: usize) -> String {
    format!("dminon:halt#{}", unit + 1)
}

fn halt(b: &mut Battle, unit: usize, duration: f64) {
    let key = halt_key(unit);
    for target in b.enemies_on_tiles(&tiles(b), TileCoverage::Occupied, true) {
        if b.actors()[target].buffs().iter().any(|f| f.key == key) {
            continue;
        }
        let mut mark = Buff::new(&key, Value::Null);
        mark.source = Some(unit);
        b.actor_mut(target).put(mark);
        if duration > 0. {
            b.status(unit, target, Status::Sluggish, duration);
        }
    }
}

fn guard_key(unit: usize) -> String {
    format!("dminon:s3#{}", unit + 1)
}

fn guard(b: &mut Battle, unit: usize) {
    let domain = tiles(b);
    let key = guard_key(unit);
    for target in 0..b.actors().len() {
        let a = &b.actors()[target];
        if !up(a) || a.is_enemy() || a.is_device() {
            continue;
        }
        // Other isolated allies are excluded from the domain.
        if target != unit && a.is_isolated() {
            continue;
        }
        if !a.body_tiles().any(|p| domain.contains(&p)) {
            continue;
        }
        let a = b.actor_mut(target);
        let held = a.buffs().iter().find(|f| f.key == key);
        let duration = held.map_or(0., |f| f.left).max(GUARD_PERIOD + 2. * DT);
        let mut buff = held
            .cloned()
            .unwrap_or_else(|| Buff::new(&key, Value::Null));
        buff.left = duration;
        buff.source = Some(unit);
        buff.injury.observe = Some(spread);
        a.put(buff);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, unit| {
        let Some(c) = b.actors()[unit].unit_config::<Kingdom>().copied() else {
            return;
        };
        // 实质坍缩, every tick: his cache, and the cut held by the first 国度 on the field with the strongest
        // value of those on the field.
        b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| {
            let Some(unit) = b.hook_owner() else { return };
            if !up(&b.actors()[unit]) {
                return;
            }
            cache_leave(b, unit);
            let providers: Vec<_> = providers(b).map(|(i, c)| (i, c.aspd_cut)).collect();
            let cut = providers.iter().map(|(_, c)| *c).fold(0., f64::max);
            if providers.first().map(|p| p.0) != Some(unit) || cut <= 0. {
                return;
            }
            for target in b.enemies_on_tiles(&tiles(b), TileCoverage::Occupied, false) {
                b.apply_strongest(
                    target,
                    COLLAPSE,
                    1.5 * DT,
                    cut,
                    json!({"aspd":-cut}),
                    Some(unit),
                );
            }
        });
        if c.slow < 0. {
            let key = format!("dminon:ambx#{}", unit + 1);
            b.every_owned_effect(unit, MODULE_PERIOD, true, move |b| {
                if up(&b.actors()[unit]) {
                    let range: Vec<_> = b.range_tiles_of(unit).collect();
                    for target in b.enemies_on_tiles(&range, TileCoverage::Collider, true) {
                        let mut buff = Buff::new(&key, json!({"moveMul": (1. + c.slow).max(0.)}));
                        buff.source = Some(unit);
                        buff.left = 0.4; // outlasts the refresh period
                        b.actor_mut(target).put(buff);
                    }
                }
                true
            });
        }
    });
    h.on_deploy.on(0, false, |b, unit, _| {
        let a = b.actor_mut(unit);
        let Some(c) = a.unit_config::<Kingdom>().copied() else {
            return;
        };
        if c.skill == S2 {
            a.content_mut().get_or_default::<Field>().s2_uses = 0;
        }
        if c.collapse <= 0. {
            return;
        }
        let deployment = a.deployment();
        b.every_owned_effect(unit, 1., false, move |b| {
            let a = &b.actors()[unit];
            if !a.alive || a.deployment() != deployment {
                return false;
            }
            if a.hidden {
                return true;
            }
            let amount = a.attack() * c.collapse;
            for target in b.enemies_on_tiles(&tiles(b), TileCoverage::Occupied, false) {
                strike(b, unit, target, amount, COLLAPSE);
            }
            true
        });
    });
    h.on_skill_open.on(0, false, |b, unit, _| {
        let Some(c) = b.actors()[unit].unit_config::<Kingdom>().copied() else {
            return;
        };
        if c.skill == S1 {
            halt(b, unit, c.sluggish);
            return;
        }
        if c.skill == S2 {
            let a = b.actor_mut(unit);
            let field = a.content_mut().get_or_default::<Field>();
            field.s2_uses += 1;
            if field.s2_uses > 1 {
                a.set_skill_time_left(None);
                if c.second_aspd != 0. {
                    a.put(Buff::new(S2_ASPD, json!({"aspd": c.second_aspd})));
                }
            }
            return;
        }
        let state = b.actor_mut(unit).content_mut().get_or_default::<Field>();
        state.cast += 1;
        let cast = state.cast;
        state.extra.clear();
        state.next_spread = f64::NEG_INFINITY;
        b.every_owned_effect(unit, GUARD_PERIOD, true, move |b| {
            let a = &b.actors()[unit];
            if !up(a) || !a.active || !a.content().get::<Field>().is_some_and(|s| s.cast == cast) {
                return false;
            }
            guard(b, unit);
            true
        });
    });
    h.on_skill_tick.on_kit::<Kingdom>(|b, unit, _| {
        if let Some(c) = b.actors()[unit]
            .unit_config::<Kingdom>()
            .filter(|c| c.skill == S1)
        {
            halt(b, unit, c.sluggish);
        }
    });
    h.on_damage_hit
        .on(NO_DODGE_PRIORITY, false, |b, target, hit| {
            use DamageCancellation::{Block, Dodge, Miss};
            let enemy = &b.actors()[target];
            if !enemy.is_enemy()
                || !matches!(hit.kind, DamageType::Phys | DamageType::Arts)
                || hit.ignored_cancellations.contains(&Dodge)
                || !providers(b).any(|(i, c)| c.skill == S2 && b.actors()[i].active)
            {
                return;
            }
            let domain = tiles(b);
            if !enemy.body_tiles().any(|tile| domain.contains(&tile)) {
                return;
            }
            hit.ignored_cancellations = match (
                hit.ignored_cancellations.contains(&Block),
                hit.ignored_cancellations.contains(&Miss),
            ) {
                (false, false) => &[Dodge],
                (true, false) => &[Block, Dodge],
                (false, true) => &[Miss, Dodge],
                (true, true) => &[Block, Miss, Dodge],
            };
        });
    h.on_before_attack.on(0, false, |b, unit, targets, _, _| {
        if !b.actors()[unit].active
            || !b.actors()[unit]
                .unit_config::<Kingdom>()
                .is_some_and(|c| c.skill == S3)
            || providers(b).count() < 2
        {
            return;
        }
        for target in b.enemies_on_tiles(&tiles(b), TileCoverage::Occupied, false) {
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, unit| {
        let Some(c) = b.actors()[unit].unit_config::<Kingdom>() else {
            return;
        };
        let skill = c.skill;
        if !up(&b.actors()[unit]) {
            cache_leave(b, unit);
        }
        if skill == S2 {
            b.actor_mut(unit).remove(S2_ASPD);
            return;
        }
        let key = if skill == S1 {
            halt_key(unit)
        } else {
            guard_key(unit)
        };
        for target in 0..b.actors().len() {
            let enemy = b.actors()[target].is_enemy();
            if (skill == S1 && b.in_enemy_list(target)) || (skill == S3 && !enemy) {
                b.actor_mut(target).remove(&key);
            }
        }
        if skill == S3 {
            b.set_extra_range(unit, Vec::new());
        }
    });
    h.on_kill_victim.on(0, false, |b, _, unit| {
        if b.actors()[unit].unit_config::<Kingdom>().is_some() && b.actors()[unit].alive {
            cache_leave(b, unit);
        }
    });
    h.on_death_context.on(20, false, |b, unit, reason, _, _| {
        let a = &b.actors()[unit];
        let Some(c) = a.unit_config::<Kingdom>().copied() else {
            return;
        };
        let (atk, mut area) = a
            .content()
            .get::<Field>()
            .and_then(|f| f.leave.as_ref())
            .filter(|(seq, _, _)| *seq == a.deployment())
            .map_or_else(
                || (a.attack(), b.range_tiles_of(unit).collect()),
                |(_, atk, tiles)| (*atk, tiles.clone()),
            );
        for tile in tiles(b) {
            if !area.contains(&tile) {
                area.push(tile);
            }
        }
        let boundary = move |b: &mut Battle| {
            for target in foes_now(b, &area, false) {
                if c.boundary > 0. {
                    strike(b, unit, target, atk * c.boundary, BOUNDARY_TAG);
                }
                if c.stun > 0. && b.actors()[target].alive {
                    b.status(unit, target, Status::Stun, c.stun);
                }
            }
        };
        if reason == DeathReason::Killed {
            b.after_effect(0.7, false, boundary); // the knockout comes 0.7 s later
        } else {
            boundary(b);
        }
    });
}
