use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, DeathReason, Flag, HealOptions, StatusEvent};
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use simcore_model::grid::Tile;
use std::collections::VecDeque;

const S1: &str = "skchr_necras_1";
const S2: &str = "skchr_necras_2";
const S3: &str = "skchr_necras_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const TOKEN: &str = "token_10043_necras_skeltn";
const TOKEN_SKILL: &str = "sktok_necras_skeltn_3";
const NORMAL: &str = "necras:normal";
const UPGRADE: &str = "necras:upgrade";
const DRAGON: &str = "necras:dragon";
const QUEUE_EVERY: f64 = 0.1;
const DELAY_UPGRADE: f64 = 0.1;

#[derive(Debug)]
struct Necras {
    cap: usize,
    upgrade: Value,
    dragon: Value,
    dragon_bat: f64,
    kill_atk: f64,
    kill_duration: f64,
    low_hp: f64,
    low_multiplier: f64,
    skill: NecrasSkill,
}

#[derive(Debug)]
enum NecrasSkill {
    Recall {
        scale: f64,
        radius: f64,
    },
    Links {
        limit: usize,
        interval: f64,
        scale: f64,
        summons: usize,
    },
    Crown {
        scale: f64,
        strikes: usize,
        limit: usize,
        hp: f64,
        stats: Value,
        reach: i32,
    },
}

#[derive(Debug)]
struct Skeleton {
    scale: f64,
    grid: Range,
}

#[derive(Debug, Default)]
struct State {
    queue: VecDeque<Option<Tile>>,
    pending: bool,
    epoch: u64,
    links: Vec<Link>,
    dragon_upgrades: usize,
    /// Tiles the special skeleton's skill reaches further forward.
    reach: i32,
}

#[derive(Debug)]
struct Link {
    target: usize,
    deployment: u32,
    flying: bool,
    done: bool,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let skill = match s.id.as_str() {
        S1 => {
            s.kind = instant_kind(s.charges);
            NecrasSkill::Recall {
                scale: n(bb, "atk_scale", 0.),
                radius: n(bb, "range_radius", 1.5),
            }
        }
        S2 => {
            s.attack.no_attack = true;
            NecrasSkill::Links {
                limit: n(bb, "max_target", 2.).floor().max(1.) as usize,
                interval: n(bb, "interval", 0.5),
                scale: n(bb, "atk_scale", 0.),
                summons: n(bb, "additional_token_cnt", 2.).floor().max(0.) as usize,
            }
        }
        S3 => {
            s.attack.no_attack = true;
            s.duration = 999.;
            s.range = grid(&raw["rangeGrid"]);
            NecrasSkill::Crown {
                scale: n(bb, "attack@atk_scale", 0.),
                strikes: n(bb, "attack@necras_s_3[attack_cnt].max_stack_cnt", 2.)
                    .floor()
                    .max(1.) as usize,
                limit: n(bb, "attack@max_stack_cnt", 6.).floor().max(0.) as usize,
                hp: n(bb, "attack@hp_ratio", 0.),
                stats: json!({
                    "hpPct":n(bb,"attack@max_hp",0.), "atkPct":n(bb,"attack@atk",0.),
                    "defPct":n(bb,"attack@def",0.), "resFlat":n(bb,"attack@magic_resistance",0.),
                    "blockCnt":n(bb,"attack@block_cnt",1.),
                }),
                reach: n(bb, "attack@ability_range_forward_extend", 1.) as i32,
            }
        }
        _ => return Err(format!("unsupported Necrass skill {}", s.id)),
    };
    let talents = &d["namedTalents"];
    let base = d["baseTalents"].get(0).unwrap_or(&talents[0]["bb"]);
    let second = &talents[1]["bb"];
    let dragon = talents
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|t| t["bb"]["base_attack_time"].as_f64().map(|_| &t["bb"]))
        .unwrap_or(&Value::Null);
    let mod_duration = n(&talents[0]["bb"], "atk_duration", 0.);
    u.board_token = Some(skeleton_kit);
    u.kit_config = Some(std::sync::Arc::new(Necras {
        cap: n(base, "max_token_cnt", 3.) as usize,
        upgrade: json!({"hpPct":n(base,"max_hp",0.),"atkPct":n(base,"atk",0.),
                        "defPct":n(base,"def",0.),"blockCnt":n(base,"block_cnt",0.)}),
        dragon: json!({"hpPct":n(dragon,"max_hp",0.),"atkPct":n(dragon,"atk",0.),
                       "defPct":n(dragon,"def",0.),"resFlat":n(dragon,"magic_resistance",0.),
                       "blockCnt":n(dragon,"block_cnt",0.)}),
        dragon_bat: n(dragon, "base_attack_time", 0.),
        kill_atk: n(&talents[0]["bb"], "atk", 0.),
        kill_duration: mod_duration,
        low_hp: n(second, "hp_ratio", 0.),
        low_multiplier: n(second, "damage_scale", 1.),
        skill,
    }));
    Ok(())
}

fn skeleton_kit(_: &UnitContent, u: &mut UnitContent, def: &Value) -> Result<bool, String> {
    if u.id != TOKEN {
        return Ok(false);
    }
    skeleton_kit_config(u, def)?;
    Ok(true)
}

fn skeleton_kit_config(u: &mut UnitContent, def: &Value) -> Result<(), String> {
    u.initial_token_flags.after.extend([
        ("necras:healFree", json!({"noHeal":true})),
        (NORMAL, json!({"noSp":true,"silence":true})),
    ]);
    let raw = &def["skill"];
    let bb = &raw["bb"];
    let attack_grid = grid(&raw["rangeGrid"]).unwrap_or_else(|| vec![[0, 0], [0, 1]]);
    if raw["id"] == TOKEN_SKILL {
        let mut skill = skill_definition(raw)?;
        skill.kind = SkillKind::Duration;
        skill.duration = n(bb, "attack@duration", n(raw, "duration", 8.));
        skill.attack.no_attack = true;
        u.skill = Some(skill);
    }
    u.kit_config = Some(std::sync::Arc::new(Skeleton {
        scale: n(bb, "attack@atk_scale", 0.),
        grid: attack_grid,
    }));
    Ok(())
}

fn up(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|f| f.key == key)
}

fn skeletons(b: &Battle, owner: usize) -> impl Iterator<Item = usize> + '_ {
    b.actors().iter().enumerate().filter_map(move |(i, a)| {
        (up(b, i) && a.summon_owner() == Some(owner) && a.unit_config::<Skeleton>().is_some())
            .then_some(i)
    })
}

fn own_grid(b: &Battle, i: usize) -> &[[i32; 2]] {
    let a = &b.actors()[i];
    a.unit_content()
        .and_then(|u| u.skill.as_ref())
        .filter(|_| a.active)
        .and_then(|s| s.range.as_deref())
        .unwrap_or_else(|| b.unextended_attack_grid(i))
}

fn strike(b: &mut Battle, i: usize, e: usize, scale: f64, tags: &[&'static str], sleep: bool) {
    let mut dmg = DamageEvent::classified(
        Some(i), DamageType::Arts, b.actors()[i].attack() * scale,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    dmg.is_skill = true;
    dmg.ignore_sleep = sleep;
    dmg.tags.extend_from_slice(tags);
    b.deal_damage(e, dmg);
}

fn s1_strike(b: &mut Battle, i: usize, j: usize) {
    let Some(Necras {
        skill: NecrasSkill::Recall { scale, radius },
        ..
    }) = b.actors()[i].unit_config::<Necras>()
    else {
        return;
    };
    let (scale, radius) = (*scale, *radius);
    if up(b, i) && scale > 0. {
        let foes = b.centre_foes_in_radius(b.actors()[j].position(), radius);
        for e in foes {
            if b.actors()[e].alive {
                strike(b, i, e, scale, &["skill", "necras:s1"], false);
            }
        }
    }
}

fn heal_skeleton(b: &mut Battle, j: usize, ratio: f64) {
    b.heal_with_options(
        j,
        j,
        b.actors()[j].max_hp() * ratio,
        HealOptions {
            ignore_heal_free: true,
            ..HealOptions::SELF
        },
    );
}

fn upgrade_one(b: &mut Battle, i: usize) {
    let Some(j) = skeletons(b, i)
        .filter(|&j| !has(b, j, DRAGON))
        .min_by(|&j, &k| {
            let (a, c) = (&b.actors()[j], &b.actors()[k]);
            has(b, j, UPGRADE)
                .cmp(&has(b, k, UPGRADE))
                .then_with(|| a.hp().total_cmp(&c.hp()))
                .then_with(|| c.s.taunt.total_cmp(&a.s.taunt))
                .then_with(|| c.aggro_order().cmp(&a.aggro_order()))
        })
    else {
        return;
    };
    if !has(b, j, UPGRADE)
        && let Some(c) = b.actors()[i].unit_config::<Necras>()
    {
        let mut buff = Buff::new(UPGRADE, c.upgrade.clone());
        buff.persist = true;
        b.actor_mut(j).put(buff);
        s1_strike(b, i, j);
    }
    heal_skeleton(b, j, 1.);
}

fn make_skeleton(b: &mut Battle, i: usize, tile: Tile) -> bool {
    let crown = b.actors()[i]
        .unit_config::<Necras>()
        .is_some_and(|c| matches!(c.skill, NecrasSkill::Crown { .. }));
    let special = crown && !skeletons(b, i).any(|j| has(b, j, DRAGON));
    let Some(j) = b.spawn_kit_token(i, TOKEN, tile, |u, d| {
        // Dynamic summons use the same definition as owned board summons.
        if skeleton_kit_config(u, d).is_err() {
            u.skill = None;
        }
    }) else {
        return false;
    };
    if special && let Some(c) = b.actors()[i].unit_config::<Necras>() {
        let mut m = c.dragon.clone();
        if let Some(token) = b.actors()[j].unit_content() {
            m["batPct"] = json!(bat_mod(c.dragon_bat, token.stats.bat, false));
        }
        let mut buff = Buff::new(DRAGON, m);
        buff.persist = true;
        let a = b.actor_mut(j);
        a.put(buff);
        a.remove(NORMAL);
        a.set_full();
        b.switch_attack_mode(j, 1);
    }
    s1_strike(b, i, j);
    true
}

fn step(b: &mut Battle, i: usize, hint: Option<Tile>) {
    let Some(c) = b.actors()[i].unit_config::<Necras>() else {
        return;
    };
    if skeletons(b, i).count() < c.cap {
        let free = b.free_ground_tiles_in_grid(i, own_grid(b, i), false);
        let tile = hint.filter(|t| free.contains(t)).or_else(|| {
            let occupied: Vec<_> = free
                .iter()
                .copied()
                .filter(|&tile| {
                    b.actors()
                        .iter()
                        .any(|e| e.is_enemy() && e.alive && !e.hidden && e.tile() == tile)
                })
                .collect();
            let candidates = if occupied.is_empty() {
                &free
            } else {
                &occupied
            };
            (!candidates.is_empty())
                .then(|| candidates[(b.rng_draw() * candidates.len() as f64) as usize])
        });
        if tile.is_some_and(|tile| make_skeleton(b, i, tile)) {
            return;
        }
    }
    upgrade_one(b, i);
}

fn queue(b: &mut Battle, i: usize, count: usize, hint: Option<Tile>) {
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    state.queue.extend(std::iter::repeat_n(hint, count));
    if state.pending {
        return;
    }
    state.pending = true;
    b.schedule_periodic(Cadence::delayed(QUEUE_EVERY), Some(i), move |b| {
        let alive = up(b, i);
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if !alive {
            state.queue.clear();
        }
        if let Some(hint) = state.queue.pop_front() {
            step(b, i, hint);
            true
        } else {
            state.pending = false;
            false
        }
    });
}

fn upgrade_dragon(b: &mut Battle, i: usize) {
    let Some(j) = skeletons(b, i).find(|&j| has(b, j, DRAGON)) else {
        return;
    };
    let Some(Necras {
        skill: NecrasSkill::Crown {
            limit,
            hp,
            stats,
            reach,
            ..
        },
        ..
    }) = b.actors()[i].unit_config::<Necras>()
    else {
        return;
    };
    let (limit, ratio, stats, reach) = (*limit, *hp, stats.clone(), *reach);
    let state = b.actor_mut(j).content_mut().get_or_default::<State>();
    state.dragon_upgrades = (state.dragon_upgrades + 1).min(limit);
    let count = state.dragon_upgrades as f64;
    let third = state.dragon_upgrades / 3;
    state.reach = reach * third as i32;
    let mut mods = json!({
        "hpPct": n(&stats,"hpPct",0.) * count,
        "atkPct": n(&stats,"atkPct",0.) * count,
        "defPct": n(&stats,"defPct",0.) * count,
    });
    let res = n(&stats, "resFlat", 0.);
    if res != 0. {
        mods["resFlat"] = json!(res * count);
    }
    if third > 0 {
        mods["blockCnt"] = json!(n(&stats, "blockCnt", 0.) * third as f64);
    }
    let mut buff = Buff::new("necras:dragonUp", mods);
    buff.persist = true;
    b.actor_mut(j).put(buff);
    heal_skeleton(b, j, ratio);
}

fn crown_strike(b: &mut Battle, i: usize, epoch: u64, left: usize, scale: f64) {
    let frame = b.frame();
    let dt = b.dt();
    if !active_cast(b, i, epoch) {
        return;
    }
    if b.actors()[i].flag(Flag::Stun) {
        b.after_effect(dt, false, move |b| crown_strike(b, i, epoch, left, scale));
        return;
    }
    // The S3 attack loops. Each cast hits at its attack event and runs its follow-up when the cast ends.
    let actor = &b.actors()[i];
    let speed_scale =
        simcore_model::clip::playback_scale(1.6, None, Some(1.), actor.interval(), 1.);
    let period = actor.attack_spacing(1.6 * speed_scale, false);
    let ticks =
        simcore_model::wave_content::event_steps_from(frame, 17. / 30., 0., 1. / speed_scale as f32);
    let hit_time = f64::from(ticks) * dt;
    let finish = (1.6 * speed_scale / dt).round().max(f64::from(ticks)) * dt;
    let start = b.time();
    let mut landed = false;
    b.schedule_periodic(Cadence::delayed(dt), Some(i), move |b| {
        if !active_cast(b, i, epoch) {
            return false;
        }
        let elapsed = b.time() - start + 1e-9;
        // A stun or freeze interrupts this attack even if it ends before the strike. Both effects set
        // Flag::Stun.
        let interrupted = b.actors()[i].flag(Flag::Stun);
        if !interrupted && !landed && elapsed >= hit_time {
            landed = true;
            for e in b.grid_targets_unsorted(i, own_grid(b, i), false) {
                strike(b, i, e, scale, &["skill", "necras:s3"], false);
            }
        }
        if !interrupted && elapsed < finish {
            return true;
        }
        // The cast ends here, whether its clip ran out or it was interrupted: S3 swallows and the loop counts.
        // The attack cooldown runs on from the swing's start.
        swallow(b, i, epoch);
        let wait = start + period - b.time();
        if left <= 1 {
            b.end_skill(i);
        } else if wait > 1e-9 {
            b.after_effect(wait, false, move |b| crown_strike(b, i, epoch, left - 1, scale));
        } else {
            crown_strike(b, i, epoch, left - 1, scale);
        }
        false
    });
}

fn swallow(b: &mut Battle, i: usize, epoch: u64) {
    let dt = b.dt();
    let Some(j) = skeletons(b, i).find(|&j| !has(b, j, DRAGON)) else {
        return;
    };
    let twice = has(b, j, UPGRADE);
    b.withdraw_token(j);
    // The dragon's upgrade is queued, including the one after the final loop.
    let deployment = b.actors()[i].deployment();
    let promote = move |b: &mut Battle| {
        let a = &b.actors()[i];
        if up(b, i)
            && a.deployment() == deployment
            && a.content().get::<State>().is_some_and(|s| s.epoch == epoch)
        {
            upgrade_dragon(b, i);
        }
    };
    b.after_effect(dt, false, promote);
    if twice {
        b.after_effect(DELAY_UPGRADE + dt, false, promote);
    }
}

fn active_cast(b: &Battle, i: usize, epoch: u64) -> bool {
    up(b, i)
        && b.actors()[i].active
        && b.actors()[i]
            .content()
            .get::<State>()
            .is_some_and(|s| s.epoch == epoch)
}

fn broken(b: &Battle, link: &Link) -> bool {
    let a = &b.actors()[link.target];
    !a.alive || a.hidden || a.deployment() != link.deployment || (!link.flying && a.is_flying())
}

fn start_links(
    b: &mut Battle,
    i: usize,
    epoch: u64,
    targets: Vec<usize>,
    duration: f64,
    interval: f64,
    scale: f64,
) {
    let links: Vec<_> = targets
        .into_iter()
        .map(|target| {
            let a = &b.actors()[target];
            Link {
                target,
                flying: a.is_flying(),
                deployment: a.deployment(),
                done: false,
            }
        })
        .collect();
    for l in &links {
        b.apply_status(Some(i), l.target, StatusEvent::own(Status::Sleep, duration));
    }
    b.actor_mut(i).content_mut().get_or_default::<State>().links = links;
    b.schedule_periodic(Cadence::immediate(interval), Some(i), move |b| {
        if !active_cast(b, i, epoch) {
            return false;
        }
        let count = b.actors()[i]
            .content()
            .get::<State>()
            .map_or(0, |s| s.links.len());
        for slot in 0..count {
            if let Some(l) = b.actors()[i]
                .content()
                .get::<State>()
                .and_then(|s| s.links.get(slot))
                && !l.done
                && !broken(b, l)
            {
                strike(b, i, l.target, scale, &["skill", "necras:s2"], true);
            }
        }
        true
    });
    b.schedule_periodic(Cadence::delayed(0.05), Some(i), move |b| {
        if !active_cast(b, i, epoch) {
            return false;
        }
        let Some(state) = b.actors()[i].content().get::<State>() else {
            return false;
        };
        let broken_links: Vec<_> = state
            .links
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.done && broken(b, l))
            .map(|(slot, l)| (slot, l.target))
            .collect();
        for (slot, target) in broken_links {
            b.actor_mut(i).content_mut().get_or_default::<State>().links[slot].done = true;
            if b.actors()[target].alive {
                b.end_status(target, Status::Sleep, i);
            }
        }
        let a = &b.actors()[i];
        if a.content()
            .get::<State>()
            .is_some_and(|s| s.links.iter().all(|l| l.done))
            || a.flag(Flag::Stun)
            || a.flag(Flag::Freeze)
            || a.flag(Flag::Silence)
        {
            b.end_skill(i);
        }
        true
    });
}

fn dragon_pulse(b: &mut Battle, j: usize, epoch: u64) -> bool {
    if !active_cast(b, j, epoch) {
        return false;
    }
    let Some(token) = b.actors()[j].unit_config::<Skeleton>() else {
        return false;
    };
    let scale = token.scale;
    let a = &b.actors()[j];
    let mut grid = token.grid.clone();
    let reach = a.content().get::<State>().map_or(0, |s| s.reach);
    simcore_model::grid::forward_extension(&token.grid, reach, |r, c| grid.push([r, c]));
    let keys = b.anchored_range_keys(j, a.tile(), a.direction(), &grid);
    for e in b.enemies_on_tiles(EnemyTiles::RangeKeys(&keys), TileCoverage::Collider, false) {
        strike(b, j, e, scale, &["summon", "skill"], false);
    }
    true
}

pub(super) fn install(h: &mut Hooks) {
    h.on_death_context.on(0, false, |b, e, reason, _, _| {
        if b.actors()[e].unit_config::<Necras>().is_some() {
            b.actor_mut(e)
                .content_mut()
                .get_or_default::<State>()
                .queue
                .clear();
            let owned: Vec<_> = skeletons(b, e).collect();
            for j in owned {
                b.withdraw_token(j);
            }
            return;
        }
        if reason != DeathReason::Killed || !b.actors()[e].is_enemy() {
            return;
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            let Some(c) = b.actors()[i].unit_config::<Necras>() else {
                continue;
            };
            if !up(b, i) {
                continue;
            }
            let mine = b.inside_range(i, e, own_grid(b, i));
            let (attack, duration) = (c.kill_atk, c.kill_duration);
            let theirs = !mine
                && duration > 0.
                && attack > 0.
                && skeletons(b, i).any(|j| b.in_current_range(j, e));
            if mine || theirs {
                if attack > 0. && duration > 0. {
                    let mut buff = Buff::new("necras:killAtk", json!({"atkPct":attack}));
                    buff.left = duration;
                    b.actor_mut(i).put(buff);
                }
                queue(b, i, 1, mine.then(|| b.actors()[e].tile()));
            }
        }
    });
    h.on_death_context.on(-5, false, |b, e, reason, _, _| {
        if reason != DeathReason::Killed {
            return;
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            let a = &b.actors()[i];
            let Some(Necras {
                skill: NecrasSkill::Links { summons, .. },
                ..
            }) = a.unit_config::<Necras>()
            else {
                continue;
            };
            if !up(b, i) || !a.active {
                continue;
            }
            let summons = *summons;
            if let Some(l) = b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .links
                .iter_mut()
                .find(|l| l.target == e && !l.done)
            {
                l.done = true;
                queue(b, i, summons, None);
            }
        }
    });
    h.on_damage_hit.from_actor(
        |b, i| b.actors()[i].unit_config::<Skeleton>().is_some() || b.actors()[i].unit_config::<Necras>().is_some(),
        0, false, |b, e, hit| {
        let Some(j) = hit.source else { return };
        let owner = if b.actors()[j].unit_config::<Skeleton>().is_some() {
            b.actors()[j].summon_owner().unwrap_or(j)
        } else {
            j
        };
        let Some(c) = b.actors()[owner].unit_config::<Necras>() else {
            return;
        };
        let a = &b.actors()[e];
        if a.is_enemy() && c.low_hp > 0. && c.low_multiplier != 1. && a.hp_ratio() < c.low_hp {
            hit.multiplier *= c.low_multiplier;
        }
    });
    h.on_skill_open.on(0, false, |b, i, sk| {
        let dt = b.dt();
        if sk.id == TOKEN_SKILL && b.actors()[i].unit_config::<Skeleton>().is_some() {
            let state = b.actor_mut(i).content_mut().get_or_default::<State>();
            state.epoch += 1;
            let epoch = state.epoch;
            dragon_pulse(b, i, epoch);
            b.schedule_periodic(Cadence::delayed(1.), Some(i), move |b| dragon_pulse(b, i, epoch));
            return;
        }
        if b.actors()[i].unit_config::<Necras>().is_none() {
            return;
        }
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.epoch += 1;
        let epoch = state.epoch;
        let Some(c) = b.actors()[i].unit_config::<Necras>() else {
            return;
        };
        // S1 and S2 take their targets at the start of the cast and act on them when it fires.
        match c.skill {
            NecrasSkill::Recall { .. } => {
                let owned = skeletons(b, i).collect();
                b.set_spell_targets(i, owned);
            }
            NecrasSkill::Links { limit, .. } => {
                let targets = b
                    .grid_targets(i, own_grid(b, i), false)
                    .into_iter()
                    .take(limit)
                    .collect();
                b.set_spell_targets(i, targets);
            }
            NecrasSkill::Crown { strikes, scale, .. } => {
                // The first strike comes one frame after the start.
                b.after_effect(dt, false, move |b| {
                    crown_strike(b, i, epoch, strikes, scale)
                });
            }
        }
    });
    // S1 recalls the skeletons taken at the start. S2, whose cast fires after 0.63 s, links the start
    // targets still alive.
    h.on_skill_spell.on(0, false, |b, i, sk| {
        let Some(c) = b.actors()[i].unit_config::<Necras>() else {
            return;
        };
        let epoch = b.actors()[i]
            .content()
            .get::<State>()
            .map_or(0, |s| s.epoch);
        let targets = b.spell_targets(i);
        match c.skill {
            NecrasSkill::Recall { .. } => {
                let mut count = 0;
                for j in targets {
                    if up(b, j) {
                        count += if has(b, j, UPGRADE) { 2 } else { 1 };
                        b.withdraw_token(j);
                    }
                }
                queue(b, i, count.max(1), None);
            }
            NecrasSkill::Links {
                interval, scale, ..
            } => {
                let targets = targets
                    .into_iter()
                    .filter(|&j| b.actors()[j].alive)
                    .collect();
                start_links(b, i, epoch, targets, sk.duration, interval, scale)
            }
            NecrasSkill::Crown { .. } => {}
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if !b.actors()[i]
            .unit_config::<Necras>()
            .is_some_and(|c| matches!(c.skill, NecrasSkill::Links { .. }))
        {
            return;
        }
        let links =
            std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<State>().links);
        for l in links {
            if !l.done && b.actors()[l.target].alive {
                b.end_status(l.target, Status::Sleep, i);
            }
        }
    });
}
