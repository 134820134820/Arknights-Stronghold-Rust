use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, DamageCancellation, DamageEvent, DeathReason, Flag, TileCoverage, Grant};
use simcore_model::grid::Tile;
use simcore_model::math::round_half_even;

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

    unit.kit_config = Some(std::sync::Arc::new(Kingdom {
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

fn tiles(b: &Battle, unit: usize) -> Vec<Tile> {
    b.range_tiles_of(unit).collect()
}

fn foes_on_domain(b: &Battle, unit: usize) -> Vec<usize> {
    b.enemies_on_tiles(&tiles(b, unit), TileCoverage::Occupied, false)
}

fn foes_now(b: &Battle, tiles: &[Tile]) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            (a.is_enemy()
                && up(a)
                && !a.flag(Flag::Untargetable)
                && !a.flag(Flag::Sleep)
                && !a.stealthed()
                && !a.is_flying()
                && a.body_tiles().any(|tile| tiles.contains(&tile)))
            .then_some(i)
        })
        .collect()
}

fn strike(b: &mut Battle, source: usize, target: usize, amount: f64, tag: &'static str, path: DamagePath) {
    let skill = tag == SPREAD_TAG;
    let mut hit = DamageEvent::classified(
        Some(source),
        if skill {
            DamageType::Phys
        } else {
            DamageType::Arts
        },
        amount,
        path,
        AttackType::Normal,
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
        for target in foes_now(b, &footprint) {
            strike(
                b,
                unit,
                target,
                b.actors()[unit].attack() * c.spread_scale,
                SPREAD_TAG,
                DamagePath::Melee,
            );
        }
    }
}

fn halt_key(unit: usize) -> String {
    format!("dminon:halt#{}", unit + 1)
}

fn halt(b: &mut Battle, unit: usize, duration: f64) {
    let key = halt_key(unit);
    for target in foes_on_domain(b, unit) {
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

/// S3: the allies on his domain are guarded while it stands.
fn guard(b: &mut Battle, unit: usize) {
    let a = &b.actors()[unit];
    let on = up(a) && a.active;
    let domain = if on { tiles(b, unit) } else { Default::default() };
    let key = guard_key(unit);
    let all = 0..b.actors().len();
    b.lease_aura(
        all,
        &key,
        None,
        Some(unit),
        |b, j| {
            let a = &b.actors()[j];
            // Reading another ally's isolation syncs its HP, so it comes before the field check.
            on && up(a)
                && !a.is_enemy()
                && !a.is_device()
                && (j == unit || !a.is_isolated())
                && a.body_tiles().any(|p| domain.contains(&p))
        },
        || {
            let mut buff = Buff::new(&key, Value::Null);
            buff.source = Some(unit);
            buff.injury.observe = Some(spread);
            buff
        },
    );
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, unit| {
        let Some(c) = b.actors()[unit].unit_config::<Kingdom>().copied() else {
            return;
        };
        // 实质坍缩, every tick: his cache, and the cut held by the first 国度 on the field with the strongest
        // value of those on the field.
        b.hooks_mut().on_tick.watch(unit, Watch::ANYONE, |b, _| {
            let Some(unit) = b.hook_owner() else { return };
            if up(&b.actors()[unit]) {
                cache_leave(b, unit);
                return;
            }
            for target in 0..b.actors().len() {
                if b.actors()[target].buffs().iter().any(|f| f.key == COLLAPSE) {
                    b.withdraw_strongest(target, COLLAPSE, unit);
                }
            }
        });
        if c.slow < 0. {
            // a scaler of the final value all of them share
            b.hold_aura_on(unit, Watch::ANYONE, move |b| {
                let on = up(&b.actors()[unit]);
                let foes = b.aura_foes(unit, "dminon:ambx", on, |e| !e.is_target_free() && !e.is_flying());
                b.lease_on(&foes, "dminon:ambx", unit, Grant::unranked(c.slow), || {
                    json!({"moveMul": (1. + c.slow).max(0.)})
                });
            });
        }
        if c.skill == S3 {
            b.hold_aura_on(unit, Watch::ANYONE, move |b| guard(b, unit));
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
        b.schedule_periodic(Cadence::immediate(1.), Some(unit), move |b| {
            let a = &b.actors()[unit];
            if !a.alive || a.deployment() != deployment {
                return false;
            }
            if a.hidden {
                return true;
            }
            let amount = a.attack() * c.collapse;
            for target in foes_on_domain(b, unit) {
                strike(b, unit, target, amount, COLLAPSE, DamagePath::Melee);
                if c.aspd_cut > 0. {
                    // This frame still counts down on it.
                    b.apply_strongest(target, COLLAPSE, 1. + b.dt(), c.aspd_cut, json!({"aspd": -c.aspd_cut}), Some(unit));
                }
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
        state.extra.clear();
        state.next_spread = f64::NEG_INFINITY;
        guard(b, unit);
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
            let enemy = &b.actors()[target];
            if !enemy.is_enemy()
                || enemy.is_flying()
                || !matches!(hit.kind, DamageType::Phys | DamageType::Arts)
                || hit.ignored_cancellations.contains(&DamageCancellation::Dodge)
                || !b.actors().iter().enumerate().any(|(i, a)| {
                    a.active
                        && up(a)
                        && a.unit_config::<Kingdom>().is_some_and(|c| c.skill == S2)
                        && b.range_tiles_of(i).any(|p| enemy.body_tiles().any(|tile| tile == p))
                })
            {
                return;
            }
            hit.ignore_dodge();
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
        let (atk, area) = a
            .content()
            .get::<Field>()
            .and_then(|f| f.leave.as_ref())
            .filter(|(seq, _, _)| *seq == a.deployment())
            .map_or_else(
                || (a.attack(), tiles(b, unit)),
                |(_, atk, tiles)| (*atk, tiles.clone()),
            );
        let boundary = move |b: &mut Battle| {
            for target in foes_now(b, &area) {
                if c.boundary > 0. {
                    strike(b, unit, target, atk * c.boundary, BOUNDARY_TAG, DamagePath::NotApplicable);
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
