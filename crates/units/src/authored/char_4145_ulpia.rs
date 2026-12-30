use simcore_engine::engine::{Cadence, First};
use simcore_engine::engine::Schedule;
use super::*;
use simcore_engine::engine::DamageEvent;
use serde_json::json;
use std::collections::BTreeMap;
use simcore_engine::engine::{Actor, Battle, Buff, CLIP_FRAME, HealOptions, Pull, TileCoverage, hooks::Hooks};
const S1: &str = "skchr_ulpia_1";
const S2: &str = "skchr_ulpia_2";
const S3: &str = "skchr_ulpia_3";
const MARKER: &str = "token_10039_ulpia_block";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
#[derive(Debug, Clone)]
struct Kit {
    range: Range,
    reach: i32,
    scale: f64,
    radius: f64,
    stun: f64,
    force: f64,
    limit: usize,
    heal: [f64; 2],
    threshold: f64,
    heal_skill: f64,
    cap: usize,
    blood: Value,
    share: Value,
    share_cap: usize,
    block_at: usize,
    extra_block: f64,
}
#[derive(Default, Debug)]
struct Anchor {
    home: Option<((i32, i32), Option<usize>)>,
}
#[derive(Debug, Default)]
struct Share(BTreeMap<usize, (u32, Schedule)>);
#[derive(Debug)]
struct BoardMarker;
#[derive(Debug, Default)]
struct Net(Option<u64>);
fn mods(hp: f64, atk: f64) -> Value {
    let mut m = json!({});
    if hp != 0. {
        m["hpFlat"] = json!(hp)
    }
    if atk != 0. {
        m["atkFlat"] = json!(atk)
    }
    m
}
pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    match sk.id.as_str() {
        S1 => sk.kind = instant_kind(sk.charges),
        S2 | S3 => {
            if sk.id == S2 {
                sk.kind = SkillKind::Toggle;
                push_mod(&mut sk.mods, "blockCnt", n(bb, "block_cnt", 0.));
            }
            attack_bonus(sk, bb);
            push_mod(&mut sk.mods, "hpPct", n(bb, "max_hp", 0.));
        }
        _ => unreachable!(),
    }
    let rec = n(tb, "heal_scale", 0.);
    if rec > 0. {
        unit.talents.push(Talent::Permanent {
            key: "ulpia:module".into(),
            mods: vec![("healingTakenMul".into(), rec)],
        });
    }
    let reach = sk
        .trigger_range
        .iter()
        .flatten()
        .filter(|p| p[0] == 0)
        .map(|p| p[1])
        .max()
        .unwrap_or(6)
        .max(1);
    unit.install_owned_hooks = Some(install_ulpia);
    unit.kit_config = Some(std::sync::Arc::new(Kit {
        range: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| unit.range.clone()),
        reach,
        scale: n(bb, "atk_scale", 0.),
        radius: n(bb, "projectile_range", 1.5),
        stun: n(bb, "stun", 0.),
        force: n(bb, "force", 1.),
        limit: n(bb, "max_target", 2.).max(1.) as usize,
        heal: [n(t, "value1", 0.), n(t, "value2", 0.)],
        threshold: n(t, "hp_ratio", 0.5),
        heal_skill: if sk.id == S2 {
            n(bb, "talent_scale", 1.)
        } else {
            1.
        },
        cap: n(t1, "max_stack_cnt", 9.).max(1.) as usize,
        blood: mods(n(t1, "max_hp", 0.), n(t1, "atk", 0.)),
        share: mods(
            n(t1, "ulpia_t_1[abyssal].max_hp", 0.),
            n(t1, "ulpia_t_1[abyssal].atk", 0.),
        ),
        share_cap: n(t1, "ulpia_t_1[abyssal].max_stack_cnt", 9.).max(1.) as usize,
        block_at: n(t1, "add_block_cnt_stack_cnt", 0.) as usize,
        extra_block: n(t1, "block_cnt", 0.),
    }));
    unit.board_token = Some(|_, u, _| {
        if u.id != MARKER {
            return Ok(false);
        }
        u.profile.no_attack = true;
        u.kit_config = Some(std::sync::Arc::new(BoardMarker));
        Ok(true)
    });
    Ok(())
}
fn stack(a: &mut Actor, key: &str, mods: &Value, cap: usize) -> usize {
    let count = a
        .buffs()
        .iter()
        .find(|b| b.key == key)
        .map_or(1, |b| (b.stacks + 1).min(cap));
    let mut buff = Buff::new(key, mods.clone());
    buff.stacks = count;
    a.put(buff);
    count
}
fn abyssal(a: &Actor) -> bool {
    matches!(
        a.character_id(),
        Some(
            "char_143_ghost"
                | "char_263_skadi"
                | "char_474_glady"
                | "char_4145_ulpia"
                | "char_1023_ghost2"
                | "char_218_cuttle"
        )
    )
}
/// Bring other Abyssal Hunters up to his stack count after 0.04 s, then once per second.
fn share_blood(b: &mut Battle, i: usize, c: &Kit) {
    let now = b.time();
    let source = &b.actors()[i];
    let mut hunters = Vec::new();
    if source.alive && !source.hidden {
        hunters.extend(b.actors().iter().enumerate().filter_map(|(j, a)| {
            (j != i && a.alive && !a.hidden && a.is_operator() && abyssal(a)).then_some((j, a.deployment()))
        }));
    }
    let blood = source.buffs().iter().find(|f| f.key == "ulpia:blood").map_or(0, |f| f.stacks).min(c.share_cap);
    let key = format!("ulpia:bloodShare:{}", i + 1);
    let mut old = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Share>().0);
    let mut held = BTreeMap::new();
    for (j, deployment) in hunters {
        let mut next = match old.remove(&j) {
            Some((d, next)) if d == deployment => next,
            _ => Cadence::new(1., First::After(0.04)).starting(now),
        };
        if next.due(now) {
            let stacks = b.actors()[j].buffs().iter().find(|f| f.key == key).map_or(0, |f| f.stacks);
            if stacks != blood {
                let mut buff = Buff::new(&key, c.share.clone());
                buff.stacks = blood;
                buff.source = Some(i);
                b.actor_mut(j).put(buff);
            }
        }
        held.insert(j, (deployment, next));
    }
    for j in old.into_keys() {
        b.actor_mut(j).remove(&key);
    }
    b.actor_mut(i).content_mut().get_or_default::<Share>().0 = held;
}
fn aim(b: &mut Battle, i: usize, c: &Kit) {
    let blocked = b.attack_candidates(i, None).into_iter().find(|&j| b.actors()[j].blocker() == Some(i));
    let main = blocked.or_else(|| {
        let mut list = b.grid_targets(i, &c.range, true);
        b.sort_enemy_targets(i, &mut list, Some(TargetPriority::Farthest));
        list.first().copied()
    });
    b.set_spell_targets(i, main.into_iter().collect());
}
/// The net takes `max_target` of the ground enemies touching a 0.8 circle on its target, the target always among
/// them, the farthest from him first.
fn pull(b: &mut Battle, i: usize, main: usize, c: &Kit) {
    let center = b.actors()[main].position();
    let mut near = b.foes_overlapping_circle(center, 0.8);
    near.retain(|&j| !b.actors()[j].is_flying());
    let home = b.actors()[i].position();
    near.sort_by(|&a, &z| {
        let dist = |j: usize| {
            let u = &b.actors()[j];
            simcore_engine::math::hypot(u.x - home.0, u.y - home.1)
        };
        (a != main)
            .cmp(&(z != main))
            .then_with(|| dist(z).total_cmp(&dist(a)))
            .then(a.cmp(&z))
    });
    for j in near.into_iter().take(c.limit) {
        let front = b.front(i);
        b.pull_enemy(i, j, Pull::hook(c.force, front));
        if b.actors()[j].alive {
            b.deal_damage(j, anchor_strike(i, b.actors()[i].s.atk * c.scale));
        }
    }
}
fn anchor(b: &mut Battle, i: usize, c: &Kit) {
    let dt = b.dt();
    let a = &b.actors()[i];
    let home = a.tile();
    let (dr, dc) = match a.dir.as_str() {
        "LEFT" => (0, -1),
        "UP" => (1, 0),
        "DOWN" => (-1, 0),
        _ => (0, 1),
    };
    let front = |d| (home.0 + dr * d, home.1 + dc * d);
    let mut stop = 0;
    if !a.is_blocking() {
        for d in 1..=c.reach {
            let p = front(d);
            if !b.open_field_tile(p) {
                break;
            }
            stop = d;
            if !b.enemies_on_tiles(&[p], TileCoverage::Occupied, true).is_empty() {
                break;
            }
        }
    }
    // The dash arrives 17 frames in, plus 2 for each tile travelled. The endpoint is locked here; the affected
    // enemies are sampled at arrival.
    let delay = (17. + 2. * f64::from(stop)) * CLIP_FRAME;
    let deployment = a.deployment();
    let cast = a.skill_casts();
    let mut travel = Buff::new("ulpia:travel", Value::Null);
    travel.flags = json!({"disarm":true});
    travel.left = delay + dt;
    // Protected for the first ten frames of the wind-up.
    let mut guard = Buff::new("ulpia:guard", Value::Null);
    guard.flags = json!({"invulnerable":true,"noBlock":true});
    guard.left = 10. * CLIP_FRAME;
    b.actor_mut(i).put(guard);
    b.actor_mut(i).put(travel);
    // Travel consumes part of the skill duration already running since activation.
    let c = c.clone();
    b.after_effect(delay, false, move |b| {
        let a = &b.actors()[i];
        if a.alive && a.active && a.deployment() == deployment && a.skill_casts() == cast {
            b.actor_mut(i).remove("ulpia:travel");
            land_anchor(b, i, &c, home, (dr, dc), stop);
        }
    });
}

fn land_anchor(b: &mut Battle, i: usize, c: &Kit, home: (i32, i32), (dr, dc): (i32, i32), stop: i32) {
    let front = |d| (home.0 + dr * d, home.1 + dc * d);
    let p = front(stop);
    let targets = b.foes_overlapping_circle((p.1.into(), p.0.into()), c.radius);
    for j in targets {
        b.deal_damage(j, anchor_strike(i, b.actors()[i].s.atk * c.scale));
        if b.actors()[j].alive {
            b.status(i, j, Status::Stun, c.stun);
        }
    }
    if !b.actors()[i].alive {
        return;
    }
    let dest = (stop > 0)
        .then(|| {
            [p, front(stop + 1)]
                .into_iter()
                .find(|&p| b.on_own_board(i, p) && b.free_ground_summon_tile(p))
        })
        .flatten();
    let Some(dest) = dest else {
        b.move_redeploy(i, home, false);
        return;
    };
    if b.move_redeploy(i, dest, false) && b.actors()[i].alive && b.actors()[i].active {
        let marker = b.spawn_kit_token(i, MARKER, home, |u, _| u.profile.no_attack = true);
        b.actor_mut(i).content_mut().insert(Anchor {
            home: Some((home, marker)),
        });
    }
}

fn begin_return(b: &mut Battle, i: usize) {
    let dt = b.dt();
    let a = &b.actors()[i];
    if !a
        .content()
        .get::<Anchor>()
        .is_some_and(|anchor| anchor.home.is_some())
    {
        return;
    }
    if !a.alive {
        return_home(b, i);
        return;
    }
    // The return withdraws the marker and restores her when its clip ends. The clip is ten frames
    // long, at most at base duration, and is not part of the S3 uptime.
    let clip = 10. * CLIP_FRAME;
    let delay = clip * simcore_model::clip::playback_scale(clip, None, Some(1.), a.interval(), 1.);
    let (deployment, cast) = (a.deployment(), a.skill_casts());
    let mut guard = Buff::new("ulpia:return", Value::Null);
    guard.flags = json!({"invulnerable":true,"noBlock":true,"noSp":true,"silence":true});
    guard.left = delay + dt;
    b.actor_mut(i).put(guard);
    b.after_effect(delay, false, move |b| {
        let a = &b.actors()[i];
        if a.alive && a.deployment() == deployment && a.skill_casts() == cast {
            b.actor_mut(i).remove("ulpia:return");
            return_home(b, i);
        }
    });
}

fn return_home(b: &mut Battle, i: usize) {
    let alive = b.actors()[i].alive;
    let Some(anchor) = b.actor_mut(i).content_mut().get_mut::<Anchor>() else {
        return;
    };
    let Some((p, marker)) = anchor.home.as_mut() else {
        return;
    };
    let p = *p;
    let marker = marker.take();
    // Knockout handling runs after skill cleanup and still needs the move state.
    if alive {
        anchor.home = None;
    }
    if let Some(j) = marker {
        b.withdraw_token(j);
    }
    if alive {
        b.move_redeploy(i, p, true);
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<BoardMarker>().is_some() {
            b.bind_to_owner_skill(i);
        }
    });
    h.on_skill_end.on(10, false, |b, i, emits| {
        if !emits || b.actors()[i].unit_config::<Kit>().is_none() {
            return;
        }
        // A landed anchor keeps its marker through the restore animation.
        // The fallback below covers board markers without a live Anchor.
        if b.actors()[i]
            .content()
            .get::<Anchor>()
            .is_some_and(|a| a.home.is_some())
        {
            return;
        }
        for marker in b.bound_skill_tokens(i) {
            let p = b.actors()[marker].tile();
            b.withdraw_token(marker);
            if b.actors()[i].alive && b.actors()[i].tile() != p {
                b.move_redeploy(i, p, true);
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Kit>().is_some() {
            for j in b.ally_indices().collect::<Vec<_>>() {
                if b.actors()[j].unit_config::<BoardMarker>().is_some()
                    && b.actors()[j].summon_owner() == Some(i)
                {
                    b.withdraw_token(j);
                }
            }
        }
    });
}

fn install_ulpia(b: &mut Battle, owner: usize) {
    let kit = b.actors()[owner].unit_config::<Kit>().unwrap().clone();
    let h = b.hooks_mut();
    if kit.share.as_object().is_some_and(|m| !m.is_empty()) {
        h.on_tick.on_owned(owner, 0, false, move |b, _| share_blood(b, owner, &kit));
    }
    h.on_damage_landing
        .to_unit(owner, 0, false, |b, i, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Kit>() {
                if a.alive && a.hp() > 0. {
                    let v = c.heal[usize::from(a.hp_ratio() <= c.threshold)]
                        * if a.active { c.heal_skill } else { 1. };
                    b.heal_with_options(i, i, v, HealOptions::SELF);
                }
            }
        });
    h.on_kill_victim.on_owned(owner, 0, false, |b, k, j| {
        let Some(k) = k else { return };
        if !b.actors()[j].is_enemy() {
            return;
        }
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Kit>() else {
            return;
        };
        if !a.alive || (i != k && !(c.block_at > 0 && abyssal(&b.actors()[k]))) {
            return;
        }
        let c = c.clone();
        let n = stack(b.actor_mut(i), "ulpia:blood", &c.blood, c.cap);
        if c.block_at > 0 && n >= c.block_at {
            b.actor_mut(i).put(Buff::new(
                "ulpia:bloodBlock",
                json!({"blockCnt":c.extra_block}),
            ));
        }
    });

    h.on_skill_open.on_owned(owner, 0, false, |b, i, k| {
        if b.hook_owner() == Some(i) && (k.id == S1 || k.id == S3) {
            let c = b.actors()[i].unit_config::<Kit>().unwrap().clone();
            if k.id == S1 {
                aim(b, i, &c)
            } else {
                anchor(b, i, &c)
            }
        }
    });
    h.on_skill_spell.on_owned(owner, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) || k.id != S1 {
            return;
        }
        let Some(&j) = b.spell_targets(i).first() else { return };
        if b.actors()[j].alive {
            let c = b.actors()[i].unit_config::<Kit>().unwrap().clone();
            let id = b.linked_projectile(i, j, 10., move |b, i, main, _| pull(b, i, main, &c));
            b.actor_mut(i).content_mut().insert(Net(Some(id)));
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            // A net of S1 still in flight is dropped when the cast ends. Other shots fly on.
            if let Some(id) = b.actor_mut(i).content_mut().get_mut::<Net>().and_then(|n| n.0.take()) {
                b.edit_projectiles(|shot| shot.id != id);
            }
            b.actor_mut(i).remove("ulpia:travel");
            b.actor_mut(i).remove("ulpia:guard");
            begin_return(b, i);
        }
    });
    h.on_knockout.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i)
            && b.actors()[i]
                .content()
                .get::<Anchor>()
                .is_some_and(|a| a.home.is_some())
        {
            b.lay_at_home(i);
        }
    });
    h.on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i)
            && let Some(anchor) = b.actor_mut(i).content_mut().get_mut::<Anchor>()
        {
            // She can be withdrawn during the return, after the skill has already been cleaned up.
            // Her marker is tracked here, independently of board tokens.
            if let Some((_, Some(marker))) = anchor.home.take()
                && b.actors()[marker].alive
            {
                b.withdraw_token(marker);
            }
        }
    });
}

fn anchor_strike(source: usize, amount: f64) -> DamageEvent {
    let mut hit = DamageEvent::classified(
        Some(source),
        DamageType::Phys,
        amount,
        DamagePath::Ranged,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit
}
