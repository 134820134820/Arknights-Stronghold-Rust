use simcore_engine::engine::{Beat, Cadence, First};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DeathReason, Flag, RedeployCost, stage::COLS};
use simcore_engine::unit_content::AttackCheck;
use simcore_model::grid::Tile;
use std::collections::BTreeMap;

pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const S1: &str = "skchr_closur_1";
const S2: &str = "skchr_closur_2";
const S3: &str = "skchr_closur_3";
const BASE: &str = "token_10066_closur_ourbase";
// two 可露希尔 raise one ally once
const GUARD: &str = "closur:s2";
const RHODES: &str = "talent:closur:rhodes";

#[derive(Clone, Copy, Debug)]
struct Base(f64);

#[derive(Clone, Copy, Debug)]
struct Setup {
    scale: f64,
    guard: f64,
    skill: Ability,
}

#[derive(Clone, Copy, Debug)]
enum Ability {
    Supply {
        cost: f64,
        per_cast: f64,
        max: f64,
        shields: i32,
        duration: f64,
    },
    Guard {
        start: f64,
        refund: f64,
        def: f64,
        block: f64,
        dp: Supply,
    },
    Slow {
        period: usize,
        max_targets: usize,
        step: f64,
        stacks: usize,
        cap: f64,
        duration: f64,
        dp: Supply,
    },
}

#[derive(Clone, Copy, Debug, Default)]
struct Supply {
    total: f64,
    step: f64,
    interval: f64,
    half_first: bool,
    elapsed: Beat,
    given: f64,
}

#[derive(Debug, Default)]
struct State {
    casts: u32,
    dp: Supply,
    attacks: usize,
    extra: usize,
    guarded: Vec<usize>,
    range: Vec<Tile>,
    blocked_only: Vec<Tile>,
    checked_at: Option<f64>,
    reinforcements: Vec<usize>,
}

#[derive(Debug, Default)]
struct Slowdown(BTreeMap<usize, (usize, f64)>);

#[derive(Debug, Default)]
struct TacticalRefresh(u32);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let dp = |name: &str, fallback| {
        let interval_key = format!("closur_s_{name}[add_cost_period].interval");
        let interval = n(
            &d["skillSteps"],
            &interval_key,
            n(bb, &interval_key, fallback),
        );
        Supply {
            total: n(bb, "cost_period", 0.),
            step: n(bb, &format!("closur_s_{name}[add_cost_period].cost"), 1.),
            interval,
            ..Default::default()
        }
    };
    let ability = match skill.id.as_str() {
        S1 => {
            skill.rule = SkillTrigger::SpFull;
            Ability::Supply {
                cost: n(bb, "cost", 0.),
                per_cast: n(bb, "cost_per_add", 0.),
                max: n(bb, "cost_add_max", f64::INFINITY),
                shields: n(bb, "shield_cnt", 1.).floor().max(1.) as i32,
                duration: skill.duration,
            }
        }
        S2 => {
            attack_bonus(skill, bb);
            skill.max_targets = Some(n(bb, "attack@max_target", 2.).floor().max(1.) as usize);
            Ability::Guard {
                start: n(bb, "cost", 0.),
                refund: n(bb, "cost_return", 0.),
                def: n(bb, "def", 0.),
                block: n(bb, "block_cnt", 0.),
                dp: dp("2", 2.),
            }
        }
        S3 => {
            bat_layered(&d["skill"], &mut skill.mods, bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false));
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
            let cap = n(bb, "attack@slow_down_max", 0.);
            Ability::Slow {
                period: n(bb, "attack_trigger_cnt", 9.).ceil().max(1.) as usize,
                max_targets: n(bb, "max_trigger_cnt", 6.).ceil().max(0.) as usize,
                step: n(bb, "attack@slow_down", 0.),
                stacks: n(bb, "attack@max_stack_cnt", 10.).floor().max(1.) as usize,
                cap: if cap > 0. { cap } else { f64::INFINITY },
                duration: n(bb, "attack@slow_down_time", 3.),
                dp: dp("3", 1.66),
            }
        }
        _ => return Err(format!("unsupported skill {}", skill.id)),
    };
    // The selected kit's base replaces the profession's generic reinforcement.
    u.profile.reinforcement_scale = None;
    u.uses_ground_path_tiles = true;
    u.board_token = Some(board_base);
    if !matches!(ability, Ability::Supply { .. }) {
        u.attack_condition = Some(may_attack);
    }
    let rhodes = n(&d["namedTalents"][1]["bb"], "atk", 0.);
    if rhodes > 0. {
        u.talents.push(Talent::RosterPermanent {
            key: RHODES.into(),
            mods: vec![("atkPct".into(), rhodes)],
            covers: |id, nation, _| super::group_tag::in_group(id, nation, "rhodes"),
            sourced: true,
            at_least: 0,
            adds: false,
        });
    }
    let floor = n(&d["namedTalents"][1]["bb"], "cost", 0.);
    if floor < 0. {
        u.talents.push(Talent::DeckCostFloor(floor));
    }
    u.kit_config = Some(std::sync::Arc::new(Setup {
        skill: ability,
        scale: n(&d["traitBb"], "atk_scale", 1.5),
        guard: n(&d["moduleTalents"], "damage_scale", 1.),
    }));
    Ok(())
}

fn configure_base(u: &mut UnitContent, def: &Value) {
    let refresh = def["talents"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|t| num(&t["bb"]["interval"]))
        .unwrap_or(15.); // 精准投放 fallback.
    u.kit_config = Some(std::sync::Arc::new(Base(refresh)));
    u.profile.no_attack = true;
    u.initial_token_flags
        .after
        .push(("closur:base", json!({"noHeal":true})));
    if let Ok(mut skill) = skill_definition(&def["skill"]) {
        skill.kind = SkillKind::Passive;
        skill.range = grid(&def["skill"]["rangeGrid"]);
        if let Some(range) = &skill.range {
            u.range.clone_from(range);
        }
        u.skill = Some(skill);
    }
}

fn board_base(_: &UnitContent, u: &mut UnitContent, def: &Value) -> Result<bool, String> {
    if u.id != BASE {
        return Ok(false);
    }
    configure_base(u, def);
    Ok(true)
}

fn bases(b: &Battle, owner: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.key() == BASE && a.summon_owner() == Some(owner))
        .map(|(j, _)| j)
        .collect()
}

fn up(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

#[derive(Debug, Default)]
struct Recharging(bool);

fn covers(b: &Battle, base: usize) -> bool {
    up(b, base) || b.actors()[base].content.get::<Recharging>().is_some_and(|r| r.0)
}

fn reinforcements(b: &mut Battle, i: usize) -> Vec<usize> {
    let now = b.time();
    if let Some(state) = b.actors()[i]
        .content
        .get::<State>()
        .filter(|s| s.checked_at == Some(now))
    {
        return state.reinforcements.clone();
    }
    let mut units = Vec::new();
    for base in bases(b, i).into_iter().filter(|&j| covers(b, j)) {
        if up(b, base) && !units.contains(&base) {
            units.push(base);
        }
        for (j, actor) in b.actors().iter().enumerate() {
            if up(b, j)
                && (actor.is_operator() || actor.is_summon())
                && !actor.device
                && (i == j || !actor.flag(Flag::Isolated))
                && b.in_current_range(base, j)
                && !units.contains(&j)
            {
                units.push(j);
            }
        }
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    state.checked_at = Some(now);
    state.reinforcements.clone_from(&units);
    units
}

fn may_attack(b: &Battle, i: usize, check: AttackCheck) -> bool {
    let (AttackCheck::Target(j) | AttackCheck::LockedTarget(j)) = check else {
        return true;
    };
    let Some(state) = b.actors()[i].content.get::<State>().filter(|s| !s.blocked_only.is_empty()) else {
        return true;
    };
    if b.actors()[j].blocker().is_some_and(|a| state.reinforcements.contains(&a)) {
        return true;
    }
    let keys: Vec<u16> = b
        .range_tiles_of(i)
        .filter(|p| !state.blocked_only.contains(p))
        .map(|(r, c)| (r * COLS + c) as u16)
        .collect();
    b.body_in_keys(j, &keys)
}

fn summon(b: &mut Battle, i: usize) {
    let pieces = bases(b, i);
    if pieces.iter().any(|&j| {
        up(b, j)
            || b.actors()[j]
                .content
                .get::<TacticalRefresh>()
                .is_some_and(|t| t.0 > 0)
    }) {
        return;
    }
    if pieces
        .iter()
        .any(|&j| b.redeploy_home(j, RedeployCost::Free))
    {
        return;
    }
    let preferred = pieces
        .iter()
        .map(|&j| &b.actors()[j])
        .find(|a| !a.uid().is_null())
        .map(|a| a.home_tile());
    if let Some(tile) = b.tactical_point_with_preference(i, preferred) {
        b.spawn_kit_token(i, BASE, tile, configure_base);
    }
}

fn recover(b: &mut Battle, i: usize, owner: usize, deployment: u32) {
    let current = b.actors()[i]
        .content
        .get::<TacticalRefresh>()
        .map_or(0, |t| t.0);
    if current != deployment || b.actors()[i].alive {
        return;
    }
    if !up(b, owner) || b.redeploy_home(i, RedeployCost::Free) {
        b.actor_mut(i).content_mut().insert(TacticalRefresh(0));
    } else {
        // Retry after 0.25 s.
        b.after_effect(0.25, false, move |b| recover(b, i, owner, deployment));
    }
}

fn tick_supply(b: &mut Battle, i: usize) {
    let dt = b.dt();
    let dp = &mut b.actor_mut(i).content_mut().get_or_default::<State>().dp;
    if dp.interval <= 0. || dp.step <= 0. {
        return;
    }
    let first = if dp.half_first { First::After(dp.interval / 2.) } else { First::AfterInterval };
    let mut produced = 0.;
    for _ in 0..dp.elapsed.advance_many(dt, Cadence::new(dp.interval, first), 8) {
        if dp.given + dp.step > dp.total + 1e-9 {
            break;
        }
        dp.given += dp.step;
        produced += dp.step;
    }
    if produced > 0. {
        b.add_dp(i, produced);
    }
}

fn slow(b: &mut Battle, i: usize, j: usize) {
    let Some(Setup {
        skill:
            Ability::Slow {
                step,
                stacks,
                cap,
                duration,
                ..
            },
        ..
    }) = b.actors()[i].unit_config::<Setup>().copied()
    else {
        return;
    };
    if step <= 0.
        || duration <= 0.
        // Only enemies can be slowed. Enemy-side devices are excluded; leaders are not.
        || !b.actors()[j].is_field_enemy()
        || !b.actors()[j].alive
    {
        return;
    }
    // 抵抗 shortens her slow, and the 迟钝 it brings ends with it. The 迟钝 itself is not resistible, so the gas
    // grenade, which lengthens resistible statuses, does not lengthen it.
    let duration = duration * b.resist_scale(j);
    let now = b.time();
    let held = b
        .actor_mut(j)
        .content_mut()
        .get_or_default::<Slowdown>()
        .0
        .entry(i)
        .or_default();
    let count = (if held.1 > now + 1e-9 { held.0 } else { 0 } + 1).min(stacks);
    *held = (count, now + duration);
    let value = cap.min(step * count as f64);
    b.apply_strongest(
        j,
        "slowdown",
        duration,
        value,
        json!({"movePct": -value, "aspdPct": -value}),
        Some(i),
    );
}

/// Each source pays once when its effect becomes active.
#[derive(Debug, Default)]
struct Refunds(Vec<usize>);

fn pay_refund(b: &mut Battle, i: usize, j: usize, refund: f64) {
    let a = &b.actors()[j];
    if !a.content.get::<Refunds>().is_some_and(|r| r.0.contains(&i))
        || !a.buffs().iter().any(|f| f.key == GUARD && f.source == Some(i))
    {
        return;
    }
    let cost = a.base_deployment_cost();
    drop_refund(b, i, j);
    b.add_dp(i, (cost * refund - 1e-9).ceil());
}

fn drop_refund(b: &mut Battle, i: usize, j: usize) {
    if b.actors()[j].content.get::<Refunds>().is_some_and(|r| r.0.contains(&i)) {
        b.actor_mut(j).content_mut().get_or_default::<Refunds>().0.retain(|&k| k != i);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, initial| {
        if b.actors()[i].unit_config::<Setup>().is_some() {
            b.actor_mut(i).content_mut().get_or_default::<State>().casts = 0;
            summon(b, i);
        }
        if b.actors()[i].content.get::<Refunds>().is_some() {
            b.actor_mut(i).content_mut().insert(Refunds::default());
        }
        if b.actors()[i].content.get::<Recharging>().is_some() {
            b.actor_mut(i).content_mut().insert(Recharging(false));
        }
        let a = &b.actors()[i];
        if initial || !a.is_operator() || a.is_move_deployment() {
            return;
        }
        let seat = a.field_seat();
        for j in b.ally_indices().collect::<Vec<_>>() {
            let a = &b.actors()[j];
            let Some(Setup {
                skill: Ability::Guard { refund, .. },
                ..
            }) = a.unit_config::<Setup>().copied()
            else {
                continue;
            };
            if j != i
                && refund > 0.
                && a.active
                && up(b, j)
                && a.field_seat() == seat
                && bases(b, j)
                    .into_iter()
                    .any(|t| covers(b, t) && b.in_current_range(t, i))
            {
                b.actor_mut(i).content_mut().get_or_default::<Refunds>().0.push(j);
            }
        }
    });
    h.on_death_context.on(-10, false, |b, i, reason, _, _| {
        if b.actors()[i].unit_config::<Setup>().is_some() {
            for j in bases(b, i) {
                b.actor_mut(j).content_mut().insert(TacticalRefresh(0));
                b.actor_mut(j).content_mut().insert(Recharging(false));
                b.withdraw_token(j);
            }
        }
        if !matches!(
            reason,
            DeathReason::Killed | DeathReason::Retreat | DeathReason::ForcedExit
        ) {
            return;
        }
        let Some(Base(delay)) = b.actors()[i].unit_config::<Base>().copied() else {
            return;
        };
        let Some(owner) = b.actors()[i].summon_owner().filter(|&j| up(b, j)) else {
            return;
        };
        b.actor_mut(i).content_mut().insert(Recharging(reason == DeathReason::Killed));
        if !b.actors()[i].uid().is_null() {
            b.recover_token_after(i, delay);
            return;
        }
        let seq = b.actors()[i].deployment();
        b.keep_token_tile(i);
        b.actor_mut(i).content_mut().insert(TacticalRefresh(seq));
        b.after_effect(delay.max(0.), false, move |b| recover(b, i, owner, seq));
    });
    h.on_damage_calculate.from_kit::<Setup>(0, false, |b, j, d| {
        if let Some(i) = d.source
            && let Some(c) = b.actors()[i].unit_config::<Setup>().copied()
            && let Some(blocker) = b.actors()[j].blocker()
            && (b.actors()[blocker].summon_owner() == Some(i) || reinforcements(b, i).contains(&blocker))
        {
            d.amount *= c.scale;
        }
    });
    h.on_damage_hit.to_actor(|b, i| !b.actors()[i].is_enemy(), 0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        if let Some(blocker) = b.actors()[i].blocker().filter(|&a| a == j) {
            for o in b.ally_indices().collect::<Vec<_>>() {
                let Some(c) = b.actors()[o]
                    .unit_config::<Setup>()
                    .filter(|c| c.guard != 1.)
                else {
                    continue;
                };
                let guard = c.guard;
                if up(b, o) && reinforcements(b, o).contains(&blocker) {
                    d.multiplier *= guard;
                }
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Setup>().copied() else {
            return;
        };
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        let dp = match c.skill {
            Ability::Supply {
                cost,
                per_cast,
                max,
                shields,
                duration,
            } => {
                let total = max.min(cost + f64::from(state.casts) * per_cast).max(0.);
                state.casts += 1;
                for j in reinforcements(b, i) {
                    let mut f = Buff::new(&format!("closur:s1:{}", i + 1), Value::Null);
                    f.source = Some(i);
                    f.shield = shields;
                    b.actor_mut(j).put(f);
                }
                let interval = duration / total;
                Supply {
                    total,
                    interval,
                    half_first: true,
                    step: 1.,
                    ..Default::default()
                }
            }
            Ability::Guard { start, dp, .. } => {
                if start > 0. {
                    b.add_dp(i, start);
                }
                dp
            }
            Ability::Slow { dp, .. } => {
                state.attacks = 0;
                state.extra = 0;
                b.actor_mut(i).remove("closur:s3");
                dp
            }
        };
        b.actor_mut(i).content_mut().get_or_default::<State>().dp = dp;
    });
    h.on_skill_tick.on_kit::<Setup>(|b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Setup>().copied() else {
            return;
        };
        tick_supply(b, i);
        if matches!(c.skill, Ability::Supply { .. }) {
            return;
        }
        let units = reinforcements(b, i);
        let mut tiles = Vec::new();
        let mut blocked = Vec::new();
        for &j in &units {
            if matches!(c.skill, Ability::Slow { .. }) {
                let extra = b.actors()[j].content.get::<State>().map(|s| &s.range);
                tiles.extend(
                    b.range_tiles_of(j)
                        .filter(|p| !extra.is_some_and(|r| r.contains(p))),
                );
            }
            blocked.extend(b.actors()[j].blocked_enemies().iter().filter_map(|&e| {
                let e = &b.actors()[e];
                (e.alive && e.blocker() == Some(j)).then(|| e.tile())
            }));
        }
        blocked.retain(|p| !tiles.contains(p));
        if !blocked.is_empty() {
            let own: Vec<_> = b.tiles_in_grid(i, &b.unit_range(i)).collect();
            blocked.retain(|p| !own.contains(p));
        }
        tiles.extend_from_slice(&blocked);
        tiles.sort_unstable();
        tiles.dedup();
        b.actor_mut(i).content_mut().get_or_default::<State>().blocked_only = blocked;
        if let Ability::Guard { def, block, refund, .. } = c.skill {
            b.lease_strongest(units.iter().copied(), GUARD, i, def, |_, _| true, |_, _| {
                json!({"defPct": def, "blockCnt": block})
            });
            let old = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<State>().guarded);
            for j in old {
                if !units.contains(&j) {
                    b.withdraw_strongest(j, GUARD, i);
                    drop_refund(b, i, j);
                }
            }
            for &j in &units {
                pay_refund(b, i, j, refund);
            }
            b.actor_mut(i).content_mut().get_or_default::<State>().guarded = units;
        }
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if state.range != tiles {
            state.range.clone_from(&tiles);
            b.set_extra_range(i, tiles);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Setup>().is_none() {
            return;
        }
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        let dp = std::mem::take(&mut state.dp);
        let guarded = std::mem::take(&mut state.guarded);
        state.range.clear();
        state.blocked_only.clear();
        if up(b, i) && dp.total - dp.given > 1e-9 {
            b.add_dp(i, dp.total - dp.given);
        }
        for j in guarded {
            b.withdraw_strongest(j, GUARD, i);
            drop_refund(b, i, j);
        }
        b.actor_mut(i).remove("closur:s3");
        b.set_extra_range(i, Vec::new());
    });
    h.on_attack_buffs.on(0, false, |b, i, j, hit| {
        if hit.is_skill() {
            slow(b, i, j);
        }
    });
    h.on_skill_attack_performed.on(0, false, |b, i, _| {
        let Some(Setup {
            skill:
                Ability::Slow {
                    period,
                    max_targets,
                    ..
                },
            ..
        }) = b.actors()[i].unit_config::<Setup>().copied()
        else {
            return;
        };
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.attacks += 1;
        if state.extra < max_targets && state.attacks >= period {
            state.attacks = 0;
            state.extra += 1;
            let extra = state.extra;
            b.actor_mut(i)
                .put(Buff::new("closur:s3", json!({"maxTargets":extra})));
        }
    });
}
