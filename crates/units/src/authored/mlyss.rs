use super::*;
use serde_json::json;
use simcore_model::combat::TriggerCondition;
use simcore_engine::engine::{
    Attr, Actor, Battle, Buff, DT, DamageEvent, DeathReason, RedeployCost,
};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::collections::BTreeSet;
const TOKEN: &str = "token_10030_mlyss_wtrman";
pub(super) const SKILLS: &[&str] = &["skchr_mlyss_1", "skchr_mlyss_2", "skchr_mlyss_3"];
const AROUND: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
#[derive(Debug, Clone, Copy)]
struct Owner {
    mode: usize,
    atk: f64,
    aspd: f64,
    cost: f64,
    cap: f64,
    interval: f64,
    bind: f64,
    regen: f64,
    dr: f64,
    cut: f64,
    first: f64,
    sp: f64,
    sp_other: f64,
    rider: f64,
    burst: f64,
    burst_sp: f64,
}
#[derive(Debug, Clone, Copy)]
struct Manifold {
    copy: f64,
    respawn: f64,
    sp: f64,
    steal: [f64; 2],
    cap: [f64; 2],
    every: u32,
    life: f64,
    force: f64,
    guard: f64,
    taunt: f64,
    clone_of: Option<usize>,
}
#[derive(Default, Debug)]
struct CopyState {
    from: Option<usize>,
    ranged: bool,
    stolen: [f64; 2],
    attacks: u32,
}
#[derive(Default, Debug)]
struct EcoDouble(bool);
#[derive(Default, Debug)]
struct Robbed([f64; 2]);
#[derive(Debug, Clone, Copy)]
struct Pending {
    tile: (i32, i32),
    id: u32,
    tries: u32,
}
#[derive(Default, Debug)]
struct Field {
    first: bool,
    acc: f64,
    paid: f64,
    next_id: u32,
    pending: Option<Pending>,
    cast: u32,
}
fn field(b: &mut Battle, o: usize) -> &mut Field {
    b.actor_mut(o).content_mut().get_or_default::<Field>()
}
fn state(b: &mut Battle, t: usize) -> &mut CopyState {
    b.actor_mut(t).content_mut().get_or_default::<CopyState>()
}
// Reads `key`, or a key that ends with it after a `.` or `]` prefix.
fn board(bb: &Value, key: &str, def: f64) -> f64 {
    bb[key]
        .as_f64()
        .or_else(|| {
            bb.as_object()?.iter().find_map(|(k, v)| {
                (k.ends_with(&format!(".{key}")) || k.ends_with(&format!("]{key}")))
                    .then(|| v.as_f64())
                    .flatten()
            })
        })
        .unwrap_or(def)
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let m = &d["moduleTalents"];
    let tal = &d["namedTalents"][1]["bb"];
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))? + 1;
    let c = Owner {
        mode,
        atk: n(bb, "atk", 0.),
        aspd: n(bb, "attack_speed", 0.),
        cost: board(bb, "cost", if mode == 1 { 1. } else { 0. }),
        cap: n(bb, "fake_cost", 11.).floor(),
        interval: board(bb, "interval", if mode == 1 { 1.364 } else { 2. }).max(if mode == 1 {
            0.1
        } else {
            0.2
        }),
        bind: if mode == 3 {
            board(bb, "duration", 1.5)
        } else {
            0.
        },
        regen: n(bb, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        dr: n(bb, "damage_resistance", 0.),
        cut: n(tal, "cost", 0.),
        first: n(tal, "runtime_cost", 0.),
        sp: if m["atk_scale"].is_number() {
            0.
        } else {
            n(m, "sp", 0.)
        },
        sp_other: n(m, "sp_other", 0.),
        rider: n(m, "ep_damage_ratio", 0.),
        burst: n(m, "atk_scale", 0.),
        burst_sp: if m["atk_scale"].is_number() {
            n(m, "sp", 0.)
        } else {
            0.
        },
    };
    k.kind = SkillKind::Duration;
    k.mods = vec![("atkPct".into(), c.atk)];
    if mode == 1 {
        k.mods.push(("aspd".into(), c.aspd));
    }
    u.kit_config = Some(std::sync::Arc::new(c));
    u.install_owned_hooks = Some(install_mlyss);
    u.board_token = Some(|_, u, raw| {
        if u.id != TOKEN {
            return Ok(false);
        }
        let skill = copy_skill(raw)?;
        manifold(u, raw, None, Some(skill));
        Ok(true)
    });
    Ok(())
}
fn copy_skill(raw: &Value) -> Result<SkillContent, String> {
    let mut k = skill_definition(&raw["skill"])?;
    k.kind = SkillKind::Toggle;
    k.rule = SkillTrigger::Official;
    k.trigger_conditions = vec![TriggerCondition::Always];
    k.sp_type = SpType::Time;
    Ok(k)
}
fn manifold(
    u: &mut UnitContent,
    raw: &Value,
    clone_of: Option<usize>,
    skill: Option<SkillContent>,
) {
    let tal = |key: &str| {
        raw["talents"]
            .as_array()
            .and_then(|v| v.iter().find(|t| t["bb"][key].is_number()))
            .map(|t| &t["bb"])
            .unwrap_or(&Value::Null)
    };
    let s = tal("steal_atk");
    let atk = n(s, "steal_atk", 0.);
    let cap = n(s, "steal_atk_max", f64::INFINITY);
    u.kit_config = Some(std::sync::Arc::new(Manifold {
        copy: n(tal("scale"), "scale", 1.),
        respawn: n(tal("scale"), "interval", 25.),
        sp: n(tal("sp"), "sp", 0.),
        steal: [atk, n(s, "steal_def", atk)],
        cap: [cap, n(s, "steal_def_max", cap)],
        every: board(s, "max_stack_cnt", 10.).floor().max(1.) as u32,
        life: n(s, "interval", 25.),
        force: n(&raw["skill"]["bb"], "force", 0.),
        guard: n(tal("damage_scale"), "damage_scale", 1.),
        taunt: n(tal("taunt_level"), "taunt_level", 0.),
        clone_of,
    }));
    u.install_owned_hooks = Some(install_manifold);
    u.profile.no_attack = true;
    u.attack_hit_count = Some(|state, hits| {
        if state.get::<EcoDouble>().is_some_and(|double| double.0) {
            hits * 2
        } else {
            hits
        }
    });
    u.skill = skill;
}
fn spawn(b: &mut Battle, o: usize, p: (i32, i32), copy: Option<usize>) -> Option<usize> {
    let row = b.actors()[o].summon_row(TOKEN)?.clone();
    let skill = if copy.is_none() {
        Some(copy_skill(&row.definition).ok()?)
    } else {
        None
    };
    b.spawn_defined_token(
        o,
        &row,
        p,
        simcore_engine::engine::SummonPlacement::Tile,
        |u, raw| manifold(u, raw, copy, skill),
    )
}
// Operators counted as 莱茵生命.
fn rhine(a: &Actor) -> bool {
    matches!(
        a.character_id(),
        Some(
            "char_108_silent"
                | "char_128_plosis"
                | "char_202_demkni"
                | "char_249_mlyss"
                | "char_1047_halo2"
                | "char_135_halo"
                | "char_1031_slent2"
        )
    )
}
fn mine(b: &Battle, o: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.alive
                && !a.hidden
                && a.summon_owner() == Some(o)
                && a.unit_config::<Manifold>().is_some()
        })
        .map(|(i, _)| i)
        .collect()
}
fn copied(b: &Battle, o: usize) -> Vec<usize> {
    mine(b, o)
        .into_iter()
        .filter(|&j| {
            b.actors()[j]
                .content
                .get::<CopyState>()
                .is_some_and(|s| s.from.is_some())
        })
        .collect()
}
// The operator copied on each tile, kept per summoner for the whole battle: a token deployed again on the
// same tile copies the same operator.
#[derive(Default, Debug)]
struct CopyTargets(std::collections::BTreeMap<(i32, i32), usize>);

fn copy_target(b: &mut Battle, t: usize, o: usize) -> Option<usize> {
    let tile = b.actors()[t].tile();
    if let Some(&src) = b.actors()[o].content().get::<CopyTargets>().and_then(|cards| cards.0.get(&tile)) {
        return Some(src);
    }
    let src = choose_card(b, tile, o)?;
    b.actor_mut(o).content_mut().get_or_default::<CopyTargets>().0.insert(tile, src);
    Some(src)
}

// Chooses the operator to copy by its row and column offset from the token's tile: the smallest offset wins,
// and rows or columns before the token's wrap around to rank last.
fn choose_card(b: &Battle, (r, c): (i32, i32), o: usize) -> Option<usize> {
    const HEIGHT: i32 = 36;
    const WIDTH: i32 = 55;
    let seat = b.actors()[o].field_seat()?;
    // An operator waiting to redeploy still counts, and its home tile is used rather than its current position.
    // Operators in hand do not count.
    b.board_operators(seat)
        .min_by_key(|&j| {
            let (y, x) = b.actors()[j].home_tile();
            // Positive differences use the candidate's absolute arena coordinate.
            // A column origin only adds the same constant to all wrapped columns,
            // which already rank after every unwrapped column on a 21-wide field.
            let row = if r > y { b.arena_row(seat, y) + HEIGHT } else { y - r };
            let col = if c > x { x + WIDTH } else { x - c };
            row + col * HEIGHT
        })
}
fn copy_into(b: &mut Battle, t: usize, src: usize, scale: f64, ranged: bool) {
    b.actor_mut(t).remove("mlyss:stolen");
    b.copy_combat_form(t, src, scale, ranged);
    *state(b, t) = CopyState {
        from: Some(src),
        ranged,
        ..Default::default()
    };
}
fn buff_manifold(b: &mut Battle, o: usize, t: usize, c: Owner) {
    let mut m = json!({"atkPct":c.atk});
    if c.aspd != 0. {
        m["aspd"] = json!(c.aspd);
    }
    let mut v = Buff::new("mlyss:s3", m);
    v.left = b.actors()[o].time_left;
    b.actor_mut(t).put(v);
}
fn reinforcement(b: &mut Battle, o: usize) {
    let mut pieces: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.summon_owner() == Some(o)
                && a.unit_config::<Manifold>()
                    .is_some_and(|c| c.clone_of.is_none())
        })
        .map(|(j, _)| j)
        .collect();
    let mut t = pieces.iter().copied().find(|&j| b.actors()[j].alive);
    if t.is_none() {
        if let Some(j) = pieces
            .iter()
            .copied()
            .find(|&j| b.redeploy_home(j, RedeployCost::Free))
        {
            t = Some(j);
        }
    }
    if t.is_none() {
        pieces.sort_by_key(|&j| {
            let a = &b.actors()[j];
            (a.uid().is_null(), std::cmp::Reverse(a.deployment()))
        });
        let p = pieces
            .iter()
            .map(|&j| b.actors()[j].home_tile())
            .find(|&p| {
                b.battlefield().can_stand_ranged(p)
                    && !b.reserved(p, None)
                    && b.base_range_tiles_of(o).any(|v| v == p)
            })
            .or_else(|| b.tactical_point(o));
        if let Some(p) = p {
            t = spawn(b, o, p, None);
        }
    }
    if t.is_some() {
        b.set_reinforcement(o, t);
    }
}
// Brings the token back after a defeat.
fn restore(b: &mut Battle, o: usize, id: u32) {
    let Some(mut p) = field(b, o).pending.take() else {
        return;
    };
    if p.id != id {
        field(b, o).pending = Some(p);
        return;
    }
    if p.tries > 120
        || !b.actors()[o].alive
        || mine(b, o).iter().any(|&j| {
            b.actors()[j]
                .unit_config::<Manifold>()
                .unwrap()
                .clone_of
                .is_none()
        })
    {
        return;
    }
    if b.reserved(p.tile, None) || spawn(b, o, p.tile, None).is_none() {
        p.tries += 1;
        field(b, o).pending = Some(p);
        b.after_effect(1., false, move |b| restore(b, o, id));
    }
}
// The best free neighbouring tile that can hold a ranged unit; the first one wins ties.
fn split_tile(b: &Battle, t: usize) -> Option<(i32, i32)> {
    let (r, c) = b.actors()[t].tile();
    let mut best = None;
    let mut dist = f64::INFINITY;
    for p in [(r + 1, c), (r - 1, c), (r, c + 1), (r, c - 1)] {
        if b.reserved(p, None) || !b.battlefield().can_stand_ranged(p) {
            continue;
        }
        let d = b
            .actors()
            .iter()
            .filter(|e| e.is_enemy() && e.alive && !e.hidden)
            .map(|e| simcore_engine::math::hypot(e.x - f64::from(p.1), e.y - f64::from(p.0)))
            .fold(f64::INFINITY, f64::min);
        if best.is_none() || d < dist - 1e-9 {
            best = Some(p);
            dist = d;
        }
    }
    best
}
// Upkeep of S2 and of the blocking token's module aura.
fn hold_eco(b: &mut Battle, o: usize, c: Owner) {
    let active = b.actors()[o].alive && b.actors()[o].active;
    let mut sheltered = Vec::new();
    for t in 0..b.actors().len() {
        let a = &b.actors()[t];
        if a.summon_owner() != Some(o) {
            continue;
        }
        let Some(def) = a.unit_config::<Manifold>().copied() else {
            continue;
        };
        let live = a.alive && !a.hidden;
        if c.mode == 2 {
            let m = a.content().get::<CopyState>();
            let ranged = m.is_some_and(|m| m.ranged);
            let copied = m.is_some_and(|m| m.from.is_some());
            // S2 mutates the profile held by shots already in flight, even when the source has fallen.
            b.actor_mut(t).content_mut().get_or_default::<EcoDouble>().0 = active && ranged && live;
            let melee = active && copied && !ranged && live;
            b.hold_stats(t, "mlyss:eco", melee.then(|| [(Attr::HpRegenRatio, c.regen)]));
            if melee {
                sheltered.push(t);
            }
        }
        if def.taunt > 0. {
            let all = 0..b.actors().len();
            b.lease_strongest(
                all,
                "mlyss:exposed",
                t,
                def.taunt,
                |b, j| live && b.actors()[j].alive && b.actors()[j].blocker() == Some(t),
                |_, _| json!({"taunt":def.taunt}),
            );
        }
    }
    if c.mode == 2 && c.dr > 0. {
        let all = 0..b.actors().len();
        b.lease_protect(all, o, |_, j| sheltered.contains(&j).then_some(c.dr));
    }
}
// The pulse of every melee copy when S3 starts.
fn pulse(b: &mut Battle, o: usize, c: Owner) {
    for t in copied(b, o) {
        if b.actors()[t].content.get::<CopyState>().unwrap().ranged {
            continue;
        }
        let p = b.actors()[t].position();
        let force = b.actors()[t].unit_config::<Manifold>().unwrap().force;
        for j in b.grid_targets(t, AROUND, false) {
            if b.actors()[j].blocker() != Some(t) {
                b.pull_enemy(j, force, p, p, 0.6708);
            }
        }
        for j in b.actors()[t].blocked_enemies().to_vec() {
            if b.actors()[j].alive {
                b.status(o, j, Status::Stun, c.interval + 0.1);
            }
        }
    }
}
fn owner_cast(b: &mut Battle, o: usize, c: Owner) {
    if c.mode == 1 {
        let f = field(b, o);
        f.acc = 0.;
        f.paid = 0.;
    } else {
        b.add_dp(o, c.cost);
    }
    let mut ranged = false;
    for t in mine(b, o) {
        buff_manifold(b, o, t, c);
        ranged |= b.actors()[t]
            .content
            .get::<CopyState>()
            .is_some_and(|s| s.ranged);
    }
    if c.mode == 3 {
        if ranged {
            for t in mine(b, o) {
                b.actor_mut(t).set_full();
            }
            if let Some(p) = field(b, o).pending {
                restore(b, o, p.id);
            }
        }
        let f = field(b, o);
        f.cast += 1;
        let seq = f.cast;
        b.every_owned_effect(o, c.interval, true, move |b| {
            if !b.actors()[o].active || field(b, o).cast != seq {
                return false;
            }
            pulse(b, o, c);
            true
        });
    }
}
// On attack, a melee copy steals stats and a ranged copy splits.
fn on_attack(b: &mut Battle, t: usize, targets: &[usize], c: Manifold) {
    let Some(m) = b.actors()[t]
        .content
        .get::<CopyState>()
        .filter(|m| m.from.is_some())
    else {
        return;
    };
    if m.ranged {
        if c.clone_of.is_some() {
            return;
        }
        let m = state(b, t);
        m.attacks += 1;
        if !m.attacks.is_multiple_of(c.every) {
            return;
        }
        let Some(o) = b.actors()[t].summon_owner() else {
            return;
        };
        if let Some(p) = split_tile(b, t) {
            if let Some(j) = spawn(b, o, p, Some(t)) {
                b.expire_token_after(j, c.life);
            }
        }
        return;
    }
    let mut changed = false;
    for &j in targets {
        if !b.actors()[j].alive || !b.actors()[j].is_enemy() {
            continue;
        }
        let m = state(b, t);
        let gains =
            std::array::from_fn::<_, 2, _>(|i| c.steal[i].min(c.cap[i] - m.stolen[i]).max(0.));
        if gains == [0.; 2] {
            break;
        }
        for i in 0..2 {
            m.stolen[i] += gains[i];
        }
        let v = &mut b.actor_mut(j).content_mut().get_or_default::<Robbed>().0;
        for i in 0..2 {
            v[i] += gains[i];
        }
        let mut buff = Buff::new("mlyss:robbed", json!({"atkFlat":-v[0],"defFlat":-v[1]}));
        buff.source = Some(t);
        b.actor_mut(j).put(buff);
        changed = true;
    }
    if changed {
        let [atk, def] = state(b, t).stolen;
        b.actor_mut(t).put(Buff::new(
            "mlyss:stolen",
            json!({"atkFlat":atk,"defFlat":def}),
        ));
    }
}
// Talent effects when a token is deployed.
fn deployed(b: &mut Battle, t: usize, o: usize, token: Manifold, c: Owner) {
    if let Some(src) = token.clone_of {
        copy_into(b, t, src, 1., true);
        return;
    }
    let f = field(b, o);
    f.pending = None;
    let first = !f.first;
    f.first = true;
    if first && token.sp > 0. {
        b.gain_skill_points(t, token.sp, SpSource::Talent, SpGainOptions::default());
    }
    if b.actors()[o].active {
        buff_manifold(b, o, t, c);
    }
}
fn cut_cost(b: &mut Battle, i: usize, change: f64) {
    let a = b.actor_mut(i);
    a.set_base_deployment_cost((a.base_deployment_cost() + change).max(0.));
}

pub(super) fn install(h: &mut Hooks) {
    h.on_battle_start.on(0, false, |b| {
        let mut handled = BTreeSet::new();
        for o in 0..b.operator_count() {
            let a = &b.actors()[o];
            let Some(c) = a.unit_config::<Owner>().copied() else {
                continue;
            };
            let seat = a.field_seat();
            if !handled.insert(seat) {
                continue;
            }
            let mut ops: Vec<_> = (0..b.operator_count())
                .filter(|&j| {
                    let a = &b.actors()[j];
                    a.is_operator() && a.field_seat() == seat && rhine(a)
                })
                .collect();
            ops.sort_by_key(|&j| b.actors()[j].deployment());
            for (idx, j) in ops.into_iter().enumerate() {
                cut_cost(b, j, c.cut + if idx == 0 { c.first } else { 0. });
            }
        }
    });
    // A piece that joins mid-fight: a Rhine takes the cut of the owner already there, and an owner brings it to her
    // seat, with herself the first Rhine to deploy.
    h.install_unit.on(0, false, |b, i| {
        if i < b.operator_count() || !b.actors()[i].is_operator() || !rhine(&b.actors()[i]) {
            return;
        }
        let seat = b.actors()[i].field_seat();
        let held = (0..i)
            .filter(|&o| b.actors()[o].field_seat() == seat)
            .find_map(|o| b.actors()[o].unit_config::<Owner>().copied());
        if let Some(c) = held {
            cut_cost(b, i, c.cut);
        } else if let Some(c) = b.actors()[i].unit_config::<Owner>().copied() {
            for j in 0..=i {
                let a = &b.actors()[j];
                if a.is_operator() && a.field_seat() == seat && rhine(a) {
                    cut_cost(b, j, c.cut + if j == i { c.first } else { 0. });
                }
            }
        }
    });
}

fn install_mlyss(b: &mut Battle, i: usize) {
    withdraw_tokens_on_exit(b, i);
    let c = *b.actors()[i].unit_config::<Owner>().unwrap();
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, t, _| {
        let o = b.hook_owner().unwrap();
        if b.actors()[t].summon_owner() == Some(o)
            && let Some(token) = b.actors()[t].unit_config::<Manifold>().copied()
        {
            let c = *b.actors()[o].unit_config::<Owner>().unwrap();
            deployed(b, t, o, token, c);
        }
    });
    b.hooks_mut()
        .on_skill_open
        .on_owned(i, 0, false, |b, i, _| {
            let o = b.hook_owner().unwrap();
            if i == o {
                let c = *b.actors()[o].unit_config::<Owner>().unwrap();
                owner_cast(b, i, c);
            } else if b.actors()[i].summon_owner() == Some(o)
                && let Some(c) = b.actors()[i].unit_config::<Manifold>().copied()
            {
                let Some((o, &owner)) = summon_owner_config::<Owner>(b, i) else {
                    return;
                };
                if let Some(src) = copy_target(b, i, o) {
                    let u = b.actors()[src].unit_content().unwrap();
                    let ranged = u
                        .deployment_position
                        .map_or(u.profile.attack == "ranged", |pos| {
                            pos == DeploymentPosition::Ranged
                        });
                    copy_into(b, i, src, c.copy, ranged);
                    if c.clone_of.is_none() {
                        b.suppress_auto_deploy_next_poll(i);
                    }
                    let sp = owner.sp;
                    if sp > 0. && rhine(&b.actors()[src]) {
                        b.gain_skill_points(o, sp, SpSource::Talent, SpGainOptions::default());
                    }
                } else {
                    b.end_skill(i);
                    let cost = b.actors()[i].current_sp_cost().unwrap_or(0.);
                    b.gain_skill_points(i, cost, SpSource::Refund, SpGainOptions::default());
                }
            }
        });
    b.hooks_mut()
        .on_death_context
        .on_owned(i, 0, false, |b, t, reason, _, _| {
            let o = b.hook_owner().unwrap();
            if t == o {
                field(b, t).pending = None;
                return;
            }
            if b.actors()[t].summon_owner() != Some(o) {
                return;
            }
            let Some(c) = b.actors()[t]
                .unit_config::<Manifold>()
                .copied()
                .filter(|c| c.clone_of.is_none() && reason == DeathReason::Killed)
            else {
                return;
            };
            if !b.actors()[t].uid().is_null() {
                b.respawn_hand_token_after(t, c.respawn);
                return;
            }
            if mine(b, o).into_iter().any(|j| {
                b.actors()[j]
                    .unit_config::<Manifold>()
                    .unwrap()
                    .clone_of
                    .is_none()
            }) {
                return;
            }
            let tile = b.actors()[t].home_tile();
            let f = field(b, o);
            f.next_id += 1;
            let id = f.next_id;
            f.pending = Some(Pending { tile, id, tries: 0 });
            b.after_effect(c.respawn, false, move |b| restore(b, o, id));
        });
    b.hooks_mut()
        .on_attack
        .on_owned(i, 0, false, |b, t, targets, _, _| {
            if b.actors()[t].summon_owner() != b.hook_owner() {
                return;
            }
            if let Some(c) = b.actors()[t]
                .unit_config::<Manifold>()
                .copied()
                .filter(|_| b.actors()[t].alive)
            {
                on_attack(b, t, targets, c);
            }
        });
    b.hooks_mut()
        .on_damage_taken
        .on_owned(i, 0, false, |b, j, d, _| {
            let Some(src) = d.source else { return };
            let o = b.hook_owner().unwrap();
            let a = &b.actors()[src];
            let c = *b.actors()[o].unit_config::<Owner>().unwrap();
            if a.summon_owner() == Some(o)
                && d.is_attack
                && c.bind > 0.
                && b.actors()[o].active
                && a.content.get::<CopyState>().is_some_and(|s| s.ranged)
                && b.actors()[j].alive
            {
                b.status(o, j, Status::Bind, c.bind);
            }
        });

    b.set_skill_trigger_areas(i, copied, true, None);
    b.hold_block_aura(i, move |b| hold_eco(b, i, c));
    if c.mode == 2 {
        b.hooks_mut()
            .on_before_attack
            .on_owned(i, 0, false, |b, t, targets, _, _| {
                let a = &b.actors()[t];
                if !a.content.get::<CopyState>().is_some_and(|s| s.ranged) {
                    return;
                }
                let o = b.hook_owner().unwrap();
                if b.actors()[t].summon_owner() == Some(o) && b.actors()[o].active {
                    let js = b.unsorted_range_targets(t);
                    if !js.is_empty() {
                        let j = (b.rng_draw() * js.len() as f64) as usize;
                        targets.clear();
                        targets.push(js[j]);
                    }
                }
            });
    }
    if c.sp_other > 0. {
        b.hooks_mut()
            .on_deploy
            .on_owned(i, 0, false, |b, j, initial| {
                let o = b.hook_owner().unwrap();
                if initial
                    || !rhine(&b.actors()[j])
                    || b.actors()[j].field_seat() != b.actors()[o].field_seat()
                {
                    return;
                }
                if copied(b, o)
                    .into_iter()
                    .any(|t| b.actors()[t].content.get::<CopyState>().unwrap().from == Some(j))
                {
                    let sp = b.actors()[o].unit_config::<Owner>().unwrap().sp_other;
                    b.gain_skill_points(j, sp, SpSource::Talent, SpGainOptions::default());
                }
            });
    }
    if c.rider > 0. {
        b.hooks_mut()
            .on_damage_taken
            .on_owned(i, 0, false, |b, j, d, amount| {
                let Some(src) = d.source else { return };
                let o = b.hook_owner().unwrap();
                let a = &b.actors()[src];
                let c = *b.actors()[o].unit_config::<Owner>().unwrap();
                if src != o && a.summon_owner() != Some(o) {
                    return;
                }
                if c.rider > 0.
                    && b.actors()[o].alive
                    && b.actors()[j].is_enemy()
                    && b.actors()[j].hp() > 0.
                    && amount > 0.
                    && !matches!(d.kind, DamageType::Element | DamageType::Elemental)
                    && !d.tags.contains(&"burst")
                {
                    let mut hit =
                        DamageEvent::new(Some(src), DamageType::Element, amount * c.rider);
                    hit.element = Some("erosion");
                    hit.tags = vec!["trait", "mlyss:erosion"];
                    b.deal_damage(j, hit);
                }
            });
    }
    if c.burst > 0. || c.burst_sp > 0. {
        b.hooks_mut()
            .on_element_burst
            .on_owned(i, 0, false, |b, _, _, j, el| {
                if el != "erosion" || !b.actors()[j].is_enemy() || !b.actors()[j].alive {
                    return;
                }
                let o = b.hook_owner().unwrap();
                if !b.actors()[o].alive {
                    return;
                }
                let c = *b.actors()[o].unit_config::<Owner>().unwrap();
                let ts = mine(b, o);
                if !b.body_in_current_range(o, j)
                    && !ts.iter().any(|&t| b.body_in_current_range(t, j))
                {
                    return;
                }
                if c.burst > 0. {
                    let mut hit = DamageEvent::new(
                        Some(o),
                        DamageType::Elemental,
                        b.actors()[o].attack() * c.burst,
                    );
                    hit.element = Some("erosion");
                    hit.can_dodge = false;
                    hit.tags = vec!["talent", "mlyss:burst"];
                    b.deal_damage(j, hit);
                }
                for t in ts {
                    b.gain_skill_points(t, c.burst_sp, SpSource::Talent, SpGainOptions::default());
                }
            });
    }
    b.hooks_mut()
        .on_skill_tick
        .on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if let Some(c) = b.actors()[i]
                .unit_config::<Owner>()
                .copied()
                .filter(|c| c.mode == 1)
            {
                let f = field(b, i);
                f.acc += DT;
                let mut add = 0.;
                while f.acc + 1e-9 >= c.interval && f.paid < c.cap {
                    f.acc -= c.interval;
                    f.paid += 1.;
                    add += c.cost;
                }
                if add != 0. {
                    b.add_dp(i, add);
                }
            }
        });
    b.hooks_mut()
        .on_before_skill_cleanup
        .on_owned(i, 0, false, |b, i| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if let Some(c) = b.actors()[i].unit_config::<Owner>().copied() {
                if c.mode == 1 && b.actors()[i].alive {
                    let left = (c.cap - field(b, i).paid).max(0.);
                    b.add_dp(i, left * c.cost);
                }
                if c.mode == 3 {
                    field(b, i).cast += 1;
                }
            }
        });
    b.hooks_mut().on_deploy.on_owned(i, 50, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            reinforcement(b, i);
        }
    });
}

fn install_manifold(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Manifold>().unwrap();
    b.hooks_mut().on_deploy.on_owned(i, 20, false, |b, t, _| {
        if b.hook_owner() != Some(t)
            || b.actors()[t]
                .unit_config::<Manifold>()
                .unwrap()
                .clone_of
                .is_some()
        {
            return;
        }
        let Some(o) = b.actors()[t].summon_owner() else {
            return;
        };
        if b.actors()[t]
            .content
            .get::<CopyState>()
            .is_some_and(|s| s.from.is_some())
        {
            b.actor_mut(t).remove("mlyss:stolen");
            b.actor_mut(t).remove("mlyss:steal");
            b.restore_combat_form(t);
        }
        *state(b, t) = CopyState::default();
        b.set_reinforcement(o, Some(t));
    });
    if c.clone_of.is_none() {
        b.hooks_mut().on_before_skill_activate.on_owned(i, 0, false, |b, t, _, cancel| {
            if b.hook_owner() == Some(t)
                && b.actors()[t].summon_owner().is_none_or(|o| copy_target(b, t, o).is_none())
            {
                *cancel = true;
            }
        });
    }
    if c.guard != 1. {
        b.hooks_mut()
            .on_damage_hit
            .on_owned(i, 0, false, |b, t, d| {
                if b.hook_owner() != Some(t) {
                    return;
                }
                if let Some(c) = b.actors()[t].unit_config::<Manifold>() {
                    if c.guard > 0.
                        && c.guard < 1.
                        && d.source.is_some_and(|s| {
                            b.actors()[s].is_enemy() && b.actors()[s].blocker() == Some(t)
                        })
                    {
                        d.multiplier *= c.guard;
                    }
                }
            });
    }
}
