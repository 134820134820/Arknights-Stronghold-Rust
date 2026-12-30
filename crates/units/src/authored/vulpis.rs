use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent};
use simcore_model::json::num as numeric;
use std::collections::BTreeMap;

const S1: &str = "skchr_vulpis_1";
const S2: &str = "skchr_vulpis_2";
const S3: &str = "skchr_vulpis_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let val = |key, default| n(bb, key, default);
    let mut content = MarkedContent::from_definition(d);
    match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
        }
        S2 => {
            skill.kind = instant_kind(skill.charges);
            content.s2 = Some(Torture {
                range: grid(&raw_skill["rangeGrid"]).unwrap_or_else(|| unit.range.clone()),
                limit: val("max_target", 6.0).max(1.0) as usize,
                scale: val("atk_scale", 1.0),
                slow: val("sluggish", 0.0),
                stun: val("stun", 0.0),
            });
        }
        S3 => {
            attack_bonus(skill, bb);
            skill.range = grid(&raw_skill["rangeGrid"]);
            skill.attack.enabled = true;
            skill.attack.hit_all_blocked = Some(true);
            skill.start.push(SkillStart::Dp(content.skill_dp));
        }
        _ => unreachable!(),
    }
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(std::sync::Arc::new(content));
    unit.init_actor_state = Some(|state| state.insert(MarkedState::default()));
    Ok(())
}

#[derive(Debug)]
struct Torture {
    range: Range,
    limit: usize,
    scale: f64,
    slow: f64,
    stun: f64,
}

#[derive(Debug)]
struct MarkedContent {
    arts: f64,
    mark_seconds: f64,
    regen: f64,
    regen_delay: f64,
    dp: f64,
    skill_dp: f64,
    punish: f64,
    s2: Option<Torture>,
    skill_speed: f64,
    skill_stun: f64,
    block_atk: f64,
    block_def: f64,
}

impl MarkedContent {
    fn from_definition(d: &Value) -> Self {
        let mark = &d["namedTalents"][0]["bb"];
        let regen = &d["namedTalents"][1]["bb"];
        let skill = &d["skill"]["bb"];
        let branch = &d["traitBb"];
        Self {
            arts: numeric(mark, "atk_scale", 0.0),
            mark_seconds: numeric(mark, "interval", 10.0),
            regen: numeric(
                regen,
                "vulpis_t_2[heal][interval].hp_recovery_per_sec_by_max_hp_ratio",
                0.0,
            ),
            regen_delay: numeric(regen, "interval", 4.0),
            dp: numeric(regen, "delta_cost_increase_time", 1.0) - 1.0,
            skill_dp: numeric(skill, "cost", 0.0),
            punish: numeric(skill, "extra_damage_ratio", 0.0),
            s2: None,
            skill_speed: numeric(skill, "attack_speed", 0.0),
            skill_stun: if d["skill"]["id"] == S3 {
                numeric(skill, "attack@stun", 0.2)
            } else {
                0.0
            },
            block_atk: numeric(branch, "atk", 0.0),
            block_def: numeric(branch, "def", 0.0),
        }
    }
}

const REGEN: &str = "talent:vulpis_regen";
const BLOCK: &str = "trait:vulpis_block";
const SPEED: &str = "skill:vulpis_aspd";
const CAMOUFLAGE: &str = "vulpis:camou";

#[derive(Debug)]
struct MarkedState {
    busy: bool,
    marks: BTreeMap<usize, f64>,
    duration: f64,
    killed: bool,
}

impl Default for MarkedState {
    fn default() -> Self {
        Self {
            busy: false,
            marks: BTreeMap::new(),
            duration: 0.0,
            killed: false,
        }
    }
}

fn marked_damage(battle: &mut Battle, source: usize, target: usize, kind: DamageType) {
    let now = battle.time();
    if kind == DamageType::Element
        || !battle.actors()[target].is_enemy()
        || !battle.actors()[target].alive
    {
        return;
    }
    let a = battle.actor_mut(source);
    let Some(content) = a.unit_config::<MarkedContent>() else {
        return;
    };
    let (window, scale) = (content.mark_seconds, content.arts);
    let Some(st) = a.content_mut().get_mut::<MarkedState>() else {
        return;
    };
    if st.busy {
        return;
    }
    let marked_at = *st.marks.entry(target).or_insert(now);
    if now - marked_at > window + 1e-9 {
        return;
    }
    st.busy = true;
    let mut hit = DamageEvent::classified(
        Some(source), DamageType::Arts, a.attack() * scale,
        DamagePath::NotApplicable,
        AttackType::Addition,
    );
    hit.tags = vec!["talent", "vulpisHunt", "addition"];
    battle.deal_damage(target, hit);
    battle
        .actor_mut(source)
        .content_mut()
        .get_mut::<MarkedState>()
        .unwrap()
        .busy = false;
}

fn marked_kill(battle: &mut Battle, source: usize) {
    let a = battle.actor_mut(source);
    if a.active {
        if let Some(st) = a.content_mut().get_mut::<MarkedState>() {
            st.killed = true;
        }
    }
}

fn marked_skill_start(battle: &mut Battle, index: usize) {
    let a = battle.actor_mut(index);
    let speed = a.unit_config::<MarkedContent>().map(|c| c.skill_speed);
    let duration = a.time_left();
    let Some(st) = a.content_mut().get_mut::<MarkedState>() else {
        return;
    };
    st.killed = false;
    st.duration = duration;
    a.remove(CAMOUFLAGE);
    a.put(Buff::new(SPEED, json!({"aspd":speed.unwrap()})));
}

fn marked_skill_tick(battle: &mut Battle, index: usize) {
    let a = battle.actor_mut(index);
    let Some(st) = a.content.get::<MarkedState>() else {
        return;
    };
    let content = a.unit_config::<MarkedContent>().unwrap();
    let duration = if st.duration > 0.0 { st.duration } else { 1.0 };
    let aspd = content.skill_speed * a.time_left().max(0.0) / duration;
    a.put(Buff::new(SPEED, json!({"aspd":aspd})));
}

fn marked_skill_end(battle: &mut Battle, index: usize) {
    let a = battle.actor_mut(index);
    let Some(killed) = a.content.get::<MarkedState>().map(|st| st.killed) else {
        return;
    };
    a.remove(SPEED);
    if a.alive && killed {
        let mut buff = Buff::new(CAMOUFLAGE, Value::Null);
        buff.flags = json!({"camou": !a.is_blocking()});
        buff.source = Some(index);
        buff.ticker = Some(Cadence::delayed(0.5).ticker(0., |b, i, buff| {
            let free = !b.actors()[i].is_blocking();
            if buff.flags["camou"] != free {
                let mut updated = buff.clone();
                updated.flags["camou"] = json!(free);
                b.actor_mut(i).put(updated);
            }
        }));
        a.put(buff);
    }
}

fn skill_hit(b: &mut Battle, i: usize, enemy: usize, scale: f64, tag: &'static str, path: DamagePath) {
    let mut hit = DamageEvent::classified(
        Some(i), DamageType::Arts, b.actors()[i].attack() * scale,
        path,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit.tags = vec!["skill", tag];
    b.deal_damage(enemy, hit);
}

// S2 takes its targets when the cast starts.
fn torture_targets(b: &mut Battle, i: usize) {
    let Some(Torture { range, limit, .. }) = b.actors()[i].unit_config::<MarkedContent>().and_then(|c| c.s2.as_ref())
    else {
        return;
    };
    let limit = *limit;
    let targets = b.grid_targets(i, &range.clone(), false).into_iter().take(limit).collect();
    b.set_spell_targets(i, targets);
}

// When S2's spell fires, its DP change applies first, then the hit on each target still alive.
fn torture(b: &mut Battle, i: usize) {
    let Some(content) = b.actors()[i].unit_config::<MarkedContent>() else {
        return;
    };
    let Some(Torture { scale, slow, stun, .. }) = &content.s2 else {
        return;
    };
    let (scale, slow, stun, dp) = (*scale, *slow, *stun, content.skill_dp);
    b.add_dp(i, dp);
    for enemy in b.spell_targets(i) {
        if !b.actors()[enemy].alive {
            continue;
        }
        let slowed = b.actors()[enemy]
            .buffs
            .iter()
            .any(|buff| buff.key == "sluggish");
        skill_hit(b, i, enemy, scale, "vulpisTorture", DamagePath::Melee);
        if b.actors()[enemy].alive {
            b.status(i, enemy, Status::Sluggish, slow);
            if slowed {
                b.status(i, enemy, Status::Stun, stun);
            }
        }
    }
}

fn marked_tick(battle: &mut Battle, index: usize, now: f64) {
    let dt = battle.dt();
    let actor = &battle.actors()[index];
    if !actor.alive {
        return;
    }
    let content = actor.unit_config::<MarkedContent>().unwrap();
    let since = actor.last_hit_time().max(actor.deployed_at());
    let regen = content.regen > 0.0 && now - since >= content.regen_delay;
    let (dp, ratio) = (content.dp, content.regen);
    if dp > 0.0
        && !battle.actors()[..index].iter().any(|other| {
            other.alive
                && other.field_seat() == actor.field_seat()
                && other.unit_config::<MarkedContent>().is_some()
        })
    {
        battle.add_dp(index, battle.dp_recovery(battle.field_slot(index)) * dt * dp);
    }
    let actor = battle.actor_mut(index);
    let has = actor.buffs.iter().any(|b| b.key == REGEN);
    if regen && !has {
        actor.put(Buff::new(REGEN, json!({"hpRegenRatio":ratio})));
    } else if !regen && has {
        actor.remove(REGEN);
    }
}

fn install_owned(b: &mut Battle, unit: usize) {
    let c = b.actors()[unit].unit_config::<MarkedContent>().unwrap();
    let blocking = c.block_atk > 0. || c.block_def > 0.;
    let h = b.hooks_mut();
    // Additional damage (the hunt itself, item or bond effects) never starts a hunt.
    h.on_damage_taken
        .from_unit(unit, 0, false, |b, owner, target, damage, _| {
            if damage.attack_type != AttackType::Addition {
                marked_damage(b, owner, target, damage.kind);
            }
        });
    h.on_kill_victim.on_owned(unit, 0, false, |b, killer, _| {
        if let Some(i) = killer.filter(|&i| b.hook_owner() == Some(i)) {
            marked_kill(b, i);
        }
    });
    h.on_tick.on_owned(unit, 0, false, |b, now| {
        marked_tick(b, b.hook_owner().unwrap(), now);
    });
    if blocking {
        h.on_tick.on_owned(unit, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let actor = b.actor_mut(i);
            let content = actor.unit_config::<MarkedContent>().unwrap();
            let (atk, def) = (content.block_atk, content.block_def);
            let on = actor.alive && actor.is_blocking();
            let has = actor.buffs.iter().any(|buff| buff.key == BLOCK);
            if on && !has {
                actor.put(Buff::new(BLOCK, json!({"atkPct":atk,"defPct":def})));
            } else if !on && has {
                actor.remove(BLOCK);
            }
        });
    }
    h.on_attack_buffs.on_owned(unit, 0, false, |b, i, j, impact| {
        if b.hook_owner() != Some(i) || !impact.is_skill() {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<MarkedContent>() else {
            return;
        };
        let (punish, stun) = (c.punish, c.skill_stun);
        if punish > 0.0 {
            if b.actors()[j].alive {
                skill_hit(b, i, j, punish, "vulpisPunish", DamagePath::NotApplicable);
            }
        } else if stun > 0.0 && b.actors()[j].alive {
            b.status(i, j, Status::Stun, stun);
        }
    });
    h.on_skill_open.on_owned(unit, 0, false, |b, i, k| {
        if b.hook_owner() == Some(i) {
            match k.id.as_str() {
                // S1's DP change applies when the cast starts.
                S1 => {
                    let dp = b.actors()[i].unit_config::<MarkedContent>().map_or(0., |c| c.skill_dp);
                    b.add_dp(i, dp);
                }
                S2 => torture_targets(b, i),
                S3 if !k.cast_event_only => marked_skill_start(b, i),
                _ => {}
            }
        }
    });
    h.on_skill_spell.on_owned(unit, 0, false, |b, i, k| {
        if b.hook_owner() == Some(i) && k.id == S2 {
            torture(b, i);
        }
    });
    h.on_skill_tick.for_unit(unit, |b, i, k| {
        if k.id == S3 {
            marked_skill_tick(b, i);
        }
    });
    h.on_skill_end.on_owned(unit, 0, false, |b, i, emits| {
        if b.hook_owner() == Some(i)
            && emits
            && b.actors()[i]
                .unit_config::<MarkedContent>()
                .is_some_and(|c| c.skill_stun > 0.0)
        {
            marked_skill_end(b, i);
        }
    });
}
