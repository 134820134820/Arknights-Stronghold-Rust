use simcore_engine::engine::{Beat, Cadence};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, HealOptions, InjuryDodge, StatusEvent};
use simcore_model::grid::Tile;
use std::{collections::HashSet, sync::Arc};

const S1: &str = "skchr_chen3_1";
const S2: &str = "skchr_chen3_2";
const S3: &str = "skchr_chen3_3";
const DASH: &str = "skill:chen3:dash";
const AFTER: &str = "skill:chen3:respawn";
// Default grids, slash interval and sword wave geometry.
const X_1: &[[i32; 2]] = &[
    [2, 0],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [-2, 0],
];
const R3_12: &[[i32; 2]] = &[
    [1, 0],
    [1, 1],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [-1, 0],
    [-1, 1],
];
const WAVE_SPEED: f64 = 1.5;
const WAVE_PROBE: f64 = 0.25;
const WAVE_HIT_RADIUS: f64 = 1.3;
const SLASH_INTERVAL: f64 = 0.4;
const EVADE: &str = "talent:chen3:evade";
const UNBLOCKED: &str = "trait:chen3:unblocked";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Debug)]
struct Chen {
    unblocked: f64,
    dodge_interval: usize,
    heal_minimum: f64,
    heal_width: f64,
    dash: Option<Arc<DashProfile>>,
    wave: Option<WaveProfile>,
}

#[derive(Debug, Default)]
struct State {
    elapsed: Beat,
    seconds: usize,
    silence_ends: f64,
    silenced: Vec<usize>,
    marked: HashSet<usize>,
    extra_slashes: usize,
}

#[derive(Debug)]
struct DashProfile {
    grid: Range,
    slashes: usize,
    scale: f64,
    attack: f64,
    dodge: f64,
}

#[derive(Clone, Copy, Debug)]
struct Dash {
    underway: bool,
    first_slash: Option<f64>,
    done: usize,
    total: usize,
    target: Option<usize>,
    landing: Option<Tile>,
}

#[derive(Clone, Copy, Debug)]
struct WaveProfile {
    hp_ratio: f64,
    minimum_scale: f64,
}

#[derive(Debug)]
struct Wave {
    x: f64,
    y: f64,
    dr: i32,
    dc: i32,
    hit: HashSet<usize>,
    deployment: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let talents = &d["namedTalents"];
    let insight = &talents[0]["bb"];
    let seasons = &talents[1]["bb"];
    let minimum = n(seasons, "heal_atk_scale_min", 0.);
    skill.kind = SkillKind::Duration;
    let bb = &d["skill"]["bb"];
    if skill.id == S1 {
        skill.attack.enabled = true;
        skill.attack.hits = Some(2);
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
    } else if skill.id == S2 {
        unit.attack_condition = Some(|b, i, _| {
            !b.actors()[i]
                .content()
                .get::<Dash>()
                .is_some_and(|dash| dash.underway)
        });
    } else {
        skill.range = Some(grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| R3_12.to_vec()));
        skill.max_targets = Some(n(bb, "attack@max_target", 3.).floor().max(1.) as usize);
        skill.attack.enabled = true;
        skill.attack.hits = Some(3);
        skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
        skill.trigger_flying_in_skill_range = true;
    }
    let insight: Mods = [
        ("atkPct", n(insight, "atk", 0.)),
        ("aspd", n(insight, "attack_speed", 0.)),
    ]
    .into_iter()
    .filter(|(_, value)| *value != 0.)
    .map(|(key, value)| (key.into(), value))
    .collect();
    if !insight.is_empty() {
        unit.talents.push(Talent::Permanent {
            key: "talent:chen3:insight".into(),
            mods: insight,
        });
    }
    unit.kit_config = Some(Arc::new(Chen {
        unblocked: n(&d["traitBb"], "attack_speed", 0.),
        dodge_interval: n(seasons, "stack_time", 7.).floor().max(1.) as usize,
        heal_minimum: minimum,
        heal_width: (n(seasons, "heal_atk_scale_max", minimum + 1.) - minimum)
            .floor()
            .max(1.),
        dash: (skill.id == S2).then(|| {
            Arc::new(DashProfile {
                grid: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| X_1.to_vec()),
                slashes: n(bb, "times", 10.).floor().max(1.) as usize,
                scale: n(bb, "atk_scale", 1.),
                attack: n(bb, "chen3_s2[respawn_buff].atk", 0.),
                dodge: n(bb, "chen3_s2[respawn_buff].prob", 0.),
            })
        }),
        wave: (skill.id == S3).then(|| WaveProfile {
            hp_ratio: n(bb, "hp_ratio", 0.),
            minimum_scale: n(bb, "projectile_min_atk_scale", 0.),
        }),
    }));
    Ok(())
}

fn damage_type(_: &Battle, _: usize, hit: &DamageEvent) -> bool {
    matches!(hit.kind, DamageType::Phys | DamageType::Arts)
}

fn grant_dodge(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    if !a.buffs().iter().any(|buff| buff.key == EVADE) {
        let mut buff = Buff::new(EVADE, Value::Null);
        buff.source = Some(i);
        buff.injury.priority = -1000;
        buff.injury.dodge = Some(InjuryDodge {
            matches: damage_type,
            probability: None,
            consume_on_success: true,
        });
        a.put(buff);
    }
}

fn unblocked(b: &mut Battle, i: usize, c: &Chen) {
    if c.unblocked == 0. {
        return;
    }
    let a = b.actor_mut(i);
    let want = a.is_alive() && !a.is_hidden() && a.blocked_enemies().is_empty();
    let has = a.buffs().iter().any(|buff| buff.key == UNBLOCKED);
    if want && !has {
        a.put(Buff::new(UNBLOCKED, json!({"aspd":c.unblocked})));
    } else if !want && has {
        a.remove(UNBLOCKED);
    }
}

// Tracks the time since the most recent applied damage.
fn tick(b: &mut Battle, _: f64) {
    let dt = b.dt();
    let Some(i) = b.hook_owner() else { return };
    let Some(c) = b.actors()[i].unit_config::<Chen>().cloned() else {
        return;
    };
    if b.actors()[i].is_alive() && !b.actors()[i].is_hidden() {
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if state.elapsed.advance(dt, Cadence::delayed(1.)) {
            state.seconds += 1;
            if state.seconds >= c.dodge_interval {
                state.seconds = 0;
                grant_dodge(b, i);
                let pct = c.heal_minimum + (b.rng_draw() * c.heal_width).floor();
                b.heal_with_options(i, i, b.actors()[i].attack() * pct / 100., HealOptions::SELF);
            }
        }
    }
    unblocked(b, i, &c);
    if let Some(profile) = c.wave {
        wave_tick(b, i, profile);
    }
}

fn nearest(
    b: &Battle,
    candidates: impl IntoIterator<Item = usize>,
    exclude: Option<usize>,
    (x, y): (f64, f64),
) -> Option<usize> {
    nearest_by_distance(candidates.into_iter().filter_map(|i| {
        let actor = &b.actors()[i];
        let distance = (actor.x - x).powi(2) + (actor.y - y).powi(2);
        (Some(i) != exclude && !actor.flag(Flag::Sleep)).then(|| (i, (distance * 10.).floor()))
    }))
}

fn finish_dash(b: &mut Battle, i: usize, dash: Dash, c: &DashProfile, duration: f64) {
    let a = b.actor_mut(i);
    a.remove(DASH);
    a.content_mut().insert(Dash {
        underway: false,
        ..dash
    });
    let home = a.tile();
    let target = dash
        .target
        .filter(|&j| b.actors()[j].alive && !b.actors()[j].hidden);
    // She lands on the chosen tile only if it is free, else at home. `reserved(_, None)` also counts the
    // rest tile of a piece waiting to (re)deploy, which `reserved(_, Some(i))` skips; her own tile lands
    // her home either way.
    let tile = dash
        .landing
        .filter(|&p| target.is_some() && b.battlefield().can_stand(p) && !b.reserved(p, None))
        .unwrap_or(home);
    b.move_redeploy(i, tile, false);
    let a = b.actor_mut(i);
    if a.alive && a.active {
        a.put(Buff::new(
            AFTER,
            json!({"atkPct": c.attack, "dodgePhys": c.dodge, "dodgeArts": c.dodge}),
        ));
        a.set_skill_time_left(Some(duration));
    }
}

fn listen(b: &mut Battle, i: usize, target: usize) {
    let taken = b.ally_indices().any(|k| {
        let a = &b.actors()[k];
        k != i && a.is_alive()
            && a.content().get::<Dash>().is_some_and(|d| d.underway)
            && a.content().get::<State>().is_some_and(|s| s.marked.contains(&target))
    });
    if !taken {
        b.actor_mut(i).content_mut().get_or_default::<State>().marked.insert(target);
    }
}

fn handover(b: &mut Battle, i: usize, dash: &mut Dash, c: &DashProfile) -> bool {
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    dash.total += std::mem::take(&mut state.extra_slashes);
    let Some(target) = dash.target else {
        return false;
    };
    let a = &b.actors()[target];
    if a.is_selectable_foe() {
        return true;
    }
    let point = a.position();
    // When the target is lost, search 1.7 tiles around its centre first, then the casting grid.
    dash.target = nearest(b, b.foes_overlapping_circle(point, 1.7), Some(target), point).or_else(|| {
        nearest(
            b,
            b.grid_targets_unsorted(i, &c.grid, false),
            Some(target),
            point,
        )
    });
    dash.target.is_some()
}

fn dash_tick(b: &mut Battle, i: usize, c: &DashProfile, duration: f64) {
    let dt = b.dt();
    let Some(mut dash) = b.actors()[i]
        .content()
        .get::<Dash>()
        .copied()
        .filter(|dash| dash.underway)
    else {
        return;
    };
    b.actor_mut(i)
        .set_skill_time_left(Some(duration.max(0.01) + dt));
    let Some(start) = dash.first_slash else {
        return;
    };
    let elapsed = b.time() - start;
    if !handover(b, i, &mut dash, c) {
        finish_dash(b, i, dash, c, duration);
        return;
    }
    while dash.done < dash.total && elapsed + 1e-9 >= SLASH_INTERVAL * dash.done as f64 {
        let Some(target) = dash.target else { break };
        dash.done += 1;
        listen(b, i, target);
        let (x, y) = b.actors()[target].position();
        dash.landing = Some(((y + 0.5).floor() as i32, (x + 0.5).floor() as i32));
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Arts, b.actors()[i].attack() * c.scale,
            DamagePath::Melee,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "chen3:slash"];
        b.deal_damage(target, hit);
        if !b.actors()[i].alive || !b.actors()[i].active {
            return;
        }
        if !handover(b, i, &mut dash, c) {
            finish_dash(b, i, dash, c, duration);
            return;
        }
    }
    if dash.done >= dash.total && elapsed + 1e-9 >= SLASH_INTERVAL * dash.total as f64 {
        finish_dash(b, i, dash, c, duration);
    } else {
        b.actor_mut(i).content_mut().insert(dash);
    }
}

// Probe the terrain just ahead of the wave's current position.
fn wave_blocked(b: &Battle, wave: &Wave) -> bool {
    let r = (wave.y + f64::from(wave.dr) * WAVE_PROBE + 0.5).floor() as i32;
    let c = (wave.x + f64::from(wave.dc) * WAVE_PROBE + 0.5).floor() as i32;
    let tile = (r, c);
    let grid = b.battlefield();
    !grid.inside(tile)
        || grid.terrain_high(tile)
        || grid.is_goal(tile)
        || grid.enemy_start_tiles().any(|start| start == tile)
}

fn wave_tick(b: &mut Battle, i: usize, profile: WaveProfile) {
    let dt = b.dt();
    let a = b.actor_mut(i);
    let Some(mut wave) = a
        .content_mut()
        .get_mut::<Option<Wave>>()
        .and_then(Option::take)
    else {
        return;
    };
    if !a.alive || a.hidden || !a.active || a.deployment() != wave.deployment {
        return;
    }
    for _ in 0..4 {
        if !wave_blocked(b, &wave) {
            break;
        }
        (wave.dr, wave.dc) = (-wave.dc, wave.dr);
        wave.hit.clear();
    }
    if !wave_blocked(b, &wave) {
        wave.x += f64::from(wave.dc) * WAVE_SPEED * dt;
        wave.y += f64::from(wave.dr) * WAVE_SPEED * dt;
    }
    let candidates = b.foes_overlapping_circle((wave.x, wave.y), WAVE_HIT_RADIUS);
    b.actor_mut(i).content_mut().insert(Some(wave));
    for j in candidates {
        let target = &b.actors()[j];
        if !target.is_area_target() || target.stealthed() || target.flag(Flag::Sleep) {
            continue;
        }
        let amount =
            (target.hp() * profile.hp_ratio).max(b.actors()[i].attack() * profile.minimum_scale);
        let a = b.actor_mut(i);
        if !a.alive {
            break;
        }
        let Some(Some(wave)) = a.content_mut().get_mut::<Option<Wave>>() else {
            break;
        };
        if !wave.hit.insert(j) {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "chen3:wave"];
        b.deal_damage(j, hit);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Chen>().is_some() {
            b.hooks_mut().on_tick.on_owned(i, 0, false, tick);
            if b.actors()[i].skill_definition().is_some_and(|s| s.id == S2) {
                // Each marked victim can award one slash, whoever killed it.
                b.hooks_mut().on_enemy_death.on_owned(i, 0, false, |b, j, _| {
                    let i = b.hook_owner().unwrap();
                    let a = b.actor_mut(i);
                    if a.content().get::<Dash>().is_some_and(|dash| dash.underway) {
                        let state = a.content_mut().get_or_default::<State>();
                        if state.marked.remove(&j) {
                            state.extra_slashes += 1;
                        }
                    }
                });
            }
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Chen>().cloned() else {
            return;
        };
        let a = b.actor_mut(i);
        let moving = a.is_move_deployment();
        let held = a.buffs().iter().any(|buff| buff.key == EVADE);
        a.remove(EVADE);
        if !moving {
            a.content_mut().insert(State::default());
        } else if held {
            grant_dodge(b, i);
        }
        unblocked(b, i, &c);
    });
    let weak_damage = |b: &mut Battle, target: usize, hit: &mut DamageEvent| {
        if b.actors()[target].is_enemy()
            && hit
                .source
                .is_some_and(|i| b.actors()[i].unit_config::<Chen>().is_some())
        {
            b.retype_weakness(target, hit);
        }
    };
    h.on_damage_hit.from_kit::<Chen>(5, false, weak_damage);
    h.on_damage_calculate.from_kit::<Chen>(-10, false, weak_damage);
    h.on_damage_applied.to_kit::<Chen>(0, false, |b, i, _, amount, _| {
        if amount > 0.
            && let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>()
        {
            state.elapsed.reset();
            state.seconds = 0;
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S3 {
            let a = b.actor_mut(i);
            let (x, y) = a.position();
            let (dr, dc) = match a.direction() {
                "UP" => (1, 0),
                "DOWN" => (-1, 0),
                "LEFT" => (0, -1),
                _ => (0, 1),
            };
            let deployment = a.deployment();
            a.content_mut().insert(Some(Wave {
                x,
                y,
                dr,
                dc,
                hit: HashSet::new(),
                deployment,
            }));
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S1 {
            let end = b.time() + b.actors()[i].time_left();
            let state = b.actor_mut(i).content_mut().get_or_default::<State>();
            state.silence_ends = end;
            state.silenced.clear();
        } else if skill.id == S2
            && let Some(c) = b.actors()[i]
                .unit_config::<Chen>()
                .and_then(|c| c.dash.clone())
        {
            let mut buff = Buff::new(DASH, Value::Null);
            buff.flags = json!({"invulnerable":true, "noBlock":true, "noSp":true, "silence":true});
            b.actor_mut(i).put(buff);
            b.release_held(i);
            let target = nearest(
                b,
                b.grid_targets_unsorted(i, &c.grid, false),
                None,
                b.actors()[i].position(),
            );
            let state = b.actor_mut(i).content_mut().get_or_default::<State>();
            state.marked.clear();
            state.extra_slashes = 0;
            let dash = Dash {
                underway: true,
                first_slash: None,
                done: 0,
                total: c.slashes,
                target,
                landing: None,
            };
            if target.is_some() {
                b.actor_mut(i).content_mut().insert(dash);
            } else {
                finish_dash(b, i, dash, &c, skill.duration);
            }
        }
    });
    // The opening clip has no hit of its own. The slashes start when it ends and keep
    // its original target.
    h.on_skill_spell.on(0, false, |b, i, k| {
        if k.id == S2 {
            let now = b.time();
            if let Some(dash) = b.actor_mut(i).content_mut().get_mut::<Dash>() {
                dash.first_slash = Some(now);
            }
        }
    });
    h.on_skill_tick.on_kit::<Chen>(|b, i, skill| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Chen>()
            .and_then(|c| c.dash.clone())
        {
            dash_tick(b, i, &c, skill.duration);
        }
    });
    h.on_before_status.on(0, false, |b, _, i, event| {
        if matches!(event.status, Status::Stun | Status::Freeze)
            && b.actors()[i]
                .content()
                .get::<Dash>()
                .is_some_and(|dash| dash.underway)
        {
            event.cancel = true;
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, target, hit| {
        let source = &b.actors()[i];
        if hit.is_skill()
            && source.active
            && source
                .skill_definition()
                .is_some_and(|skill| skill.id == S1)
            && b.actors()[target].is_alive()
            && b.actors()[target].is_enemy()
        {
            let duration = source.time_left().max(0.01);
            if b.apply_status(Some(i), target, StatusEvent::own(Status::Silence, duration)) {
                let targets = &mut b
                    .actor_mut(i)
                    .content_mut()
                    .get_or_default::<State>()
                    .silenced;
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(wave) = b.actor_mut(i).content_mut().get_mut::<Option<Wave>>() {
            *wave = None;
        }
        if let Some(dash) = b.actor_mut(i).content_mut().get_mut::<Dash>() {
            dash.underway = false;
            b.actor_mut(i).remove(DASH);
            b.actor_mut(i).remove(AFTER);
        }
        let now = b.time();
        let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>() else {
            return;
        };
        let active_until = state.silence_ends;
        let affected = std::mem::take(&mut state.silenced);
        if now + 1e-9 >= active_until {
            return;
        }
        for target in affected {
            b.end_status(target, Status::Silence, i);
        }
    });
}
