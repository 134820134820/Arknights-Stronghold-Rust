// 提丰.
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, Flag,
    stage::{COLS, ROWS},
};
use simcore_model::math::hypot;
use std::{collections::HashMap, rc::Rc};

const S1: &str = "skcom_quickattack[3]";
const S2: &str = "skchr_typhon_2";
const S3: &str = "skchr_typhon_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
// S3: radius of the marked area, seconds between scans of it, and seconds between arrows.
const MARK_RADIUS: f64 = 1.3;
const MARK_SCAN: f64 = 0.2;
const RAIN_GAP: f64 = 0.1;
const FANG: &str = "talent:typhon:fang";

#[derive(Clone, Copy, Debug)]
struct Typhon {
    skill: &'static str,
    fang: f64,
    fang_max: usize,
    fang_duration: f64,
    heavy_at: f64,
    heavy_scale: f64,
    distance_bonus: f64,
    distance_min: f64,
    distance_max: f64,
    mud_scale: f64,
    mud_slow: f64,
    mud_max: usize,
    double_duration: f64,
    double_probability: f64,
    double_stun: f64,
    arrow_scale: f64,
    arrow_stun: f64,
    arrow_count: usize,
}

#[derive(Debug, Default)]
struct State {
    double_casts: u32,
    cast: u64,
    mark: Option<Mark>,
    // The last scanned area of an ended cast. Its remaining arrows still use it; the area stops changing when
    // the skill ends.
    ended: Option<(u64, Vec<usize>)>,
    mud: HashMap<usize, usize>,
}

#[derive(Debug)]
struct Mark {
    target: Option<usize>,
    position: (f64, f64),
    area: Vec<usize>,
}

struct Mud;

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let fangs = &d["namedTalents"][0]["bb"];
    let mud = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let selected = if skill.id == S1 {
        S1
    } else if skill.id == S2 {
        S2
    } else {
        S3
    };
    skill.kind = SkillKind::Duration;
    if selected == S3 {
        skill.kind = SkillKind::Ammo;
        skill.attack_finished_at = Some(1.1);
        skill.ammo = n(bb, "attack@s3_trigger_time", 8.).floor().max(1.) as usize;
        skill.attack.enabled = true;
        skill.attack.hits = Some(0);
        skill.attack.projectile = Some(Projectile::Beam);
        let edge = ROWS.max(COLS) - 1;
        skill.range = Some(
            (-edge..=edge)
                .flat_map(|r| (-edge..=edge).map(move |c| [r, c]))
                .collect(),
        );
        push_mod(
            &mut skill.mods,
            "batPct",
            bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
        );
        unit.attack_condition = Some(|b, i, _| {
            b.actors()[i]
                .content()
                .get::<State>()
                .and_then(|state| state.mark.as_ref())
                // Checked at the moment of the attack: an enemy knocked out earlier in this tick no longer counts.
                .is_none_or(|mark| mark.area.iter().any(|&j| eligible(b, i, j)))
        });
    } else {
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        if selected == S2 {
            skill.attack.enabled = true;
            skill.max_targets = Some(2);
        } else {
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        }
    }
    unit.kit_config = Some(std::sync::Arc::new(Typhon {
        skill: selected,
        fang: n(fangs, "def_penetrate", 0.),
        fang_max: n(fangs, "max_stack_cnt", 5.).floor().max(1.) as usize,
        fang_duration: n(fangs, "duration", 8.),
        heavy_at: n(fangs, "value", 3.),
        heavy_scale: if d["moduleActive"] == true {
            n(fangs, "atk_scale", 1.)
        } else {
            1.
        },
        distance_bonus: n(tb, "damage_scale", 0.),
        distance_min: n(tb, "min_dist", 1.),
        distance_max: n(tb, "max_dist", 4.5),
        mud_scale: n(mud, "atk_scale", 1.),
        mud_slow: n(mud, "sluggish", 0.),
        mud_max: n(mud, "max_stack_cnt", 1.).floor().max(1.) as usize,
        double_duration: n(bb, "first_duration", skill.duration),
        double_probability: n(bb, "attack@prob", 0.),
        double_stun: n(bb, "attack@stun", 1.),
        arrow_scale: n(bb, "attack@s3_atk_scale", 1.),
        arrow_stun: n(bb, "attack@s3_stun", 0.),
        arrow_count: n(bb, "attack@s3_max_hit_num", 4.).floor().max(1.) as usize,
    }));
    Ok(())
}

fn eligible(b: &Battle, i: usize, target: usize) -> bool {
    b.can_target_with_profile(i, target) && !b.actors()[target].flag(Flag::Sleep)
}

fn scan(b: &Battle, i: usize, (x, y): (f64, f64)) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| {
            if !eligible(b, i, j) {
                return None;
            }
            a.overlaps_circle(x, y, MARK_RADIUS).then_some(j)
        })
        .collect()
}

fn update_mark(b: &mut Battle, i: usize, rescan: bool) {
    let a = b.actor_mut(i);
    let Some(mut mark) = a
        .content_mut()
        .get_mut::<State>()
        .and_then(|state| state.mark.take())
    else {
        return;
    };
    if let Some(target) = mark.target {
        let a = &b.actors()[target];
        if a.is_alive() && !a.is_hidden() {
            mark.position = a.position();
        }
    }
    if rescan {
        mark.area = scan(b, i, mark.position);
    }
    b.actor_mut(i).content_mut().get_or_default::<State>().mark = Some(mark);
}

fn arrow(b: &mut Battle, i: usize, area: &[usize], c: Typhon) {
    let pool: Vec<_> = area
        .iter()
        .copied()
        .filter(|&target| eligible(b, i, target))
        .collect();
    if pool.is_empty() {
        return;
    }
    let j = pool[(b.rng_draw() * pool.len() as f64) as usize];
    let mut hit = DamageEvent::new(
        Some(i),
        DamageType::Phys,
        b.actors()[i].attack() * c.arrow_scale,
    );
    hit.is_skill = true;
    hit.tags = vec!["skill", "typhon:rain"];
    if b.deal_damage(j, hit) > 0. && b.actors()[j].is_alive() && c.arrow_stun > 0. {
        b.status(i, j, Status::Stun, c.arrow_stun);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        let a = b.actor_mut(i);
        if a.unit_config::<Typhon>().is_some() {
            let state = a.content_mut().get_or_default::<State>();
            state.double_casts = 0;
            state.mud.clear();
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Typhon>().copied() else {
            return;
        };
        if c.skill == S2 {
            let a = b.actor_mut(i);
            let state = a.content_mut().get_or_default::<State>();
            state.double_casts += 1;
            let duration = (state.double_casts == 1).then_some(c.double_duration);
            a.set_skill_time_left(duration);
        } else if c.skill == S3 {
            let tiles: Vec<_> = b.base_range_tiles_of(i).collect();
            let mut targets =
                b.enemies_on_tiles(&tiles, simcore_engine::engine::TileCoverage::Collider, true);
            b.sort_enemy_targets(i, &mut targets, Some(TargetPriority::Heaviest));
            let target = targets.first().copied();
            let position = b.actors()[target.unwrap_or(i)].position();
            let area = scan(b, i, position);
            let mark = Mark {
                target,
                position,
                area,
            };
            let state = b.actor_mut(i).content_mut().get_or_default::<State>();
            state.cast += 1;
            state.mark = Some(mark);
            let cast = state.cast;
            b.every_owned_effect(i, MARK_SCAN, false, move |b| {
                let state = b.actors()[i].content().get::<State>();
                if state.is_none_or(|state| state.cast != cast || state.mark.is_none()) {
                    return false;
                }
                update_mark(b, i, true);
                true
            });
        }
    });
    h.on_skill_start.on(0, false, |b, i, _| {
        let a = b.actor_mut(i);
        if a.unit_config::<Typhon>().is_some() {
            a.content_mut().get_or_default::<State>().mud.clear();
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>() {
            if let Some(mark) = state.mark.take() {
                state.ended = Some((state.cast, mark.area));
            }
            state.mud.clear();
        }
    });
    h.on_skill_tick.on(0, false, |b, i, skill| {
        if skill.id == S3 {
            update_mark(b, i, false);
        }
    });
    h.on_before_attack.on(0, false, |b, i, _, _, _| {
        let Some(c) = b.actors()[i].unit_config::<Typhon>().copied() else {
            return;
        };
        if c.fang > 0. && b.actors()[i].is_alive() {
            let a = b.actor_mut(i);
            let stacks = a
                .buffs()
                .iter()
                .find(|buff| buff.key == FANG)
                .map_or(1, |buff| buff.stacks + 1)
                .min(c.fang_max);
            let mut buff = Buff::new(FANG, json!({"defIgnorePct":c.fang}));
            buff.left = c.fang_duration;
            buff.stacks = stacks;
            a.put(buff);
        }
    });
    // S3 selects its marked target for each strike. S2 chooses
    // once per cast and retains the targets for its doubled shot.
    h.on_select_attack_targets.on(0, false, |b, i, targets| {
        let Some(c) = b.actors()[i].unit_config::<Typhon>().copied() else {
            return;
        };
        let a = &b.actors()[i];
        if !a.active {
            return;
        }
        if c.skill == S2 && targets.len() == 1 {
            targets.push(targets[0]);
        } else if let Some(mark) = a
            .content()
            .get::<State>()
            .and_then(|state| state.mark.as_ref())
        {
            let mut area = mark.area.iter().copied().filter(|&j| eligible(b, i, j));
            if let Some(j) = mark
                .target
                .filter(|j| mark.area.contains(j) && eligible(b, i, *j))
                .or_else(|| area.next())
            {
                targets.clear();
                targets.push(j);
            }
        }
    });
    // The trait filters on target weight, including non-basic rain projectiles.
    h.on_damage_calculate.on(0, false, |b, j, hit| {
        if let Some(i) = hit.source
            && let Some(c) = b.actors()[i].unit_config::<Typhon>()
            && b.actors()[j].is_enemy()
            && b.actors()[j].mass() >= c.heavy_at
        {
            hit.amount *= c.heavy_scale;
        }
    });
    // The module runs on output, after mitigation, for all delivery paths.
    h.on_damage_output.on(0, false, |b, j, hit, damage| {
        let Some(i) = hit.source else { return };
        let source = &b.actors()[i];
        let Some(c) = source.unit_config::<Typhon>() else { return };
        let target = &b.actors()[j];
        if c.distance_bonus > 0. && target.is_enemy() {
            let d = hypot(target.x - source.x, target.y - source.y);
            *damage *= 1. + c.distance_bonus
                * ((d - c.distance_min) / (c.distance_max - c.distance_min).max(1e-6))
                    .clamp(0., 1.);
        }
    });
    h.on_damage_hit.on(0, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Typhon>().copied() else {
            return;
        };
        let a = &b.actors()[j];
        if !a.is_enemy() {
            return;
        }
        if b.actors()[i].active {
            let count = b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .mud
                .entry(j)
                .or_default();
            if *count < c.mud_max {
                *count += 1;
                hit.amount *= c.mud_scale;
                hit.mark::<Mud>(i);
            }
        }
    });
    h.on_damage_taken.on(0, false, |b, j, hit, _| {
        if let Some(i) = hit.source.filter(|&i| hit.marked_by::<Mud>(i))
            && let Some(c) = b.actors()[i].unit_config::<Typhon>()
            && b.actors()[j].is_alive()
            && c.mud_slow > 0.
        {
            b.status(i, j, Status::Sluggish, c.mud_slow);
        }
    });
    h.on_attack_hit.on(0, false, |b, i, j, impact| {
        let Some(c) = b.actors()[i].unit_config::<Typhon>().copied() else {
            return;
        };
        if !impact.is_skill() {
            return;
        }
        if c.skill == S2 {
            if b.actors()[j].is_alive() && b.rng_draw() < c.double_probability {
                b.status(i, j, Status::Stun, c.double_stun);
            }
        } else if let Some(state) = b.actors()[i].content().get::<State>()
            && let Some(mark) = state.mark.as_ref()
        {
            let cast = state.cast;
            let area = Rc::new(mark.area.clone());
            arrow(b, i, &area, c);
            for k in 1..c.arrow_count {
                let launch_area = area.clone();
                b.after_projectile("projectile_chr_typhon_s3", i, RAIN_GAP * k as f64, false, move |b| {
                    // Each volley reads the current mark, so later scans update its area. After the skill
                    // ends, the last scan stays in use.
                    let area = b.actors()[i].content().get::<State>().and_then(|state| {
                        if state.cast != cast {
                            return None;
                        }
                        state
                            .mark
                            .as_ref()
                            .map(|mark| mark.area.clone())
                            .or_else(|| {
                                state
                                    .ended
                                    .as_ref()
                                    .filter(|(n, _)| *n == cast)
                                    .map(|(_, area)| area.clone())
                            })
                    });
                    arrow(b, i, area.as_deref().unwrap_or(&launch_area), c);
                });
            }
        }
    });
}
