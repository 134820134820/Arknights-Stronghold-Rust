use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_model::combat::TriggerCondition;
use simcore_engine::engine::{
    Attr, Actor, Battle, Buff, DamageEvent, DeathReason, RedeployCost,
};
use simcore_engine::engine::{Pull, SpGainOptions, SpSource};
const RHINE_COST: &str = "mlyss:rhineCost";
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
    /// What it blocks until it copies somebody.
    block: f64,
    clone_of: Option<usize>,
}
#[derive(Default, Debug)]
struct CopyState {
    from: Option<usize>,
    ranged: bool,
    stolen: [f64; 2],
    victims: std::collections::BTreeMap<(usize, u32), [f64; 2]>,
    attacks: u32,
    /// A clone's time to go.
    until: f64,
    /// Felled: it stands up again as it was.
    rises: bool,
}
#[derive(Default, Debug)]
struct EcoDouble(bool);
#[derive(Debug, Clone, Copy)]
struct Pending {
    tile: (i32, i32),
    id: u32,
    tries: u32,
    /// The one felled, whose form the new one takes.
    fallen: usize,
}
#[derive(Default, Debug)]
struct Field {
    first: bool,
    acc: Beat,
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
    u.talents.push(Talent::RosterValue {
        key: RHINE_COST,
        value: -n(&d["namedTalents"][1]["bb"], "cost", 0.),
        covers: |id, _, _| is_rhine(id),
    });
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
        block: n(tal("block_cnt"), "block_cnt", 1.),
        clone_of,
    }));
    u.install_owned_hooks = Some(install_manifold);
    u.profile.attack = "melee".into();
    u.profile.projectile = Projectile::None;
    u.profile.damage = DamageType::Arts;
    u.profile.can_hit_fly = false;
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
fn is_rhine(id: &str) -> bool {
    matches!(
        id,
        "char_108_silent"
            | "char_128_plosis"
            | "char_202_demkni"
            | "char_249_mlyss"
            | "char_1047_halo2"
            | "char_135_halo"
            | "char_1031_slent2"
    )
}
fn rhine(a: &Actor) -> bool {
    a.character_id().is_some_and(is_rhine)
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
    // An operator waiting to redeploy counts at its home tile. Operators in hand do not count.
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
    release_victims(b, t);
    b.actor_mut(t).remove("mlyss:block");
    b.copy_combat_form(t, src, scale, ranged);
    *state(b, t) = CopyState {
        from: Some(src),
        ranged,
        ..Default::default()
    };
    take_form(b, t);
}
fn take_form(b: &mut Battle, t: usize) {
    let a = &b.actors()[t];
    let Some(form) = a.content().get::<CopyState>().filter(|form| form.from.is_some()) else {
        b.switch_attack_mode(t, 1);
        return;
    };
    let skill = a
        .summon_owner()
        .filter(|&o| b.actors()[o].active)
        .and_then(|o| b.actors()[o].unit_config::<Owner>())
        .map_or(0, |c| c.mode);
    let mode = match (form.ranged, skill) {
        (true, 2) => 4,
        (true, _) => 3,
        (false, 3) => 5,
        (false, _) => 2,
    };
    b.switch_attack_mode(t, mode);
}
fn buff_manifold(b: &mut Battle, o: usize, t: usize, c: Owner) {
    let mut m = json!({"atkPct":c.atk});
    if c.aspd != 0. {
        m["aspd"] = json!(c.aspd);
    }
    let mut v = Buff::new("mlyss:s3", m);
    v.left = b.actors()[o].time_left();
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
    let risen = (!b.reserved(p.tile, None)).then(|| spawn(b, o, p.tile, None)).flatten();
    if let Some(t) = risen {
        let was = state(b, p.fallen);
        let (from, ranged, stolen, attacks) = (was.from, was.ranged, was.stolen, was.attacks);
        let victims = std::mem::take(&mut was.victims);
        if let Some(src) = from {
            let scale = b.actors()[t].unit_config::<Manifold>().unwrap().copy;
            copy_into(b, t, src, scale, ranged);
        }
        for (&(j, deployment), &loss) in &victims {
            if b.actors()[j].alive && b.actors()[j].deployment() == deployment {
                b.actor_mut(j).remove(&robbed_key(p.fallen));
                apply_loss(b, t, j, loss);
            }
        }
        let now = state(b, t);
        now.victims = victims;
        (now.stolen, now.attacks) = (stolen, attacks);
        stand_up(b, t);
    } else {
        p.tries += 1;
        field(b, o).pending = Some(p);
        b.after_effect(1., false, move |b| restore(b, o, id));
    }
}
fn stand_up(b: &mut Battle, t: usize) {
    take_form(b, t);
    let [atk, def] = state(b, t).stolen;
    if atk != 0. || def != 0. {
        b.actor_mut(t).put(Buff::new("mlyss:stolen", json!({"atkFlat":atk,"defFlat":def})));
    }
    b.actor_mut(t).clear_skill_points();
}
fn manifold_on(b: &Battle, o: usize, p: (i32, i32)) -> Option<usize> {
    mine(b, o).into_iter().find(|&j| b.actors()[j].tile() == p)
}
/// Restore an existing copy and refresh its lifetime, or create a new copy on an empty tile.
fn split_onto(b: &mut Battle, o: usize, t: usize, p: (i32, i32), life: f64) {
    let until = b.time() + life;
    if let Some(j) = manifold_on(b, o, p) {
        b.actor_mut(j).set_full();
        state(b, j).until = until;
    } else if !b.reserved(p, None)
        && b.battlefield().can_stand_ranged(p)
        && let Some(j) = spawn(b, o, p, Some(t))
    {
        state(b, j).until = until;
        fade(b, j);
    }
}
fn fade(b: &mut Battle, j: usize) {
    let left = state(b, j).until - b.time();
    let seq = b.actors()[j].deployment();
    b.after_effect(left, false, move |b| {
        if !b.actors()[j].alive || b.actors()[j].deployment() != seq {
            return;
        }
        if state(b, j).until > b.time() + 1e-6 {
            fade(b, j);
        } else {
            b.withdraw_token(j);
        }
    });
}
/// Try front, back, left and right in order. When full, use the oldest copy’s tile.
fn split_tile(b: &Battle, o: usize, t: usize) -> Option<(i32, i32)> {
    let around = neighbours(b, t);
    around
        .into_iter()
        .find(|&p| !b.reserved(p, None) && b.battlefield().can_stand_ranged(p))
        .or_else(|| {
            around
                .into_iter()
                .filter_map(|p| manifold_on(b, o, p).map(|j| (b.actors()[j].deployment(), p)))
                .min()
                .map(|(_, p)| p)
        })
}
fn neighbours(b: &Battle, t: usize) -> [(i32, i32); 4] {
    let a = &b.actors()[t];
    let (r, c) = a.tile();
    [(0, 1), (0, -1), (1, 0), (-1, 0)].map(|offset| {
        let (dr, dc) = simcore_model::grid::rotate_offset(offset, &a.dir);
        (r + dr, c + dc)
    })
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
        if a.alive && !a.hidden {
            take_form(b, t);
        }
        let a = &b.actors()[t];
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
    if c.mode == 3 {
        let holders: Vec<_> = copied(b, o)
            .into_iter()
            .filter(|&t| active && !b.actors()[t].content().get::<CopyState>().unwrap().ranged)
            .collect();
        let all = 0..b.actors().len();
        b.lease_timed_status(o, all, Status::Stun, |b, j| {
            let e = &b.actors()[j];
            e.alive && e.blocker().is_some_and(|t| holders.contains(&t))
        });
    }
    if c.mode == 2 && c.dr > 0. {
        let all = 0..b.actors().len();
        b.lease_protect(all, o, |_, j| sheltered.contains(&j).then_some(c.dr));
    }
}
fn pulse(b: &mut Battle, o: usize) {
    for t in copied(b, o) {
        if b.actors()[t].content.get::<CopyState>().unwrap().ranged {
            continue;
        }
        let front = b.front(t);
        let force = b.actors()[t].unit_config::<Manifold>().unwrap().force;
        for j in b.grid_targets(t, AROUND, false) {
            if b.actors()[j].blocker() != Some(t) {
                b.pull_enemy(t, j, Pull::draw(force, front, 0.5));
            }
        }
    }
}
fn owner_cast(b: &mut Battle, o: usize, c: Owner) {
    if c.mode == 1 {
        let f = field(b, o);
        f.acc.reset();
        f.paid = 0.;
    } else {
        b.add_dp(o, c.cost);
    }
    for t in mine(b, o) {
        buff_manifold(b, o, t, c);
    }
    if c.mode == 3 {
        for t in copied(b, o) {
            let token = *b.actors()[t].unit_config::<Manifold>().unwrap();
            if token.clone_of.is_none() && b.actors()[t].content().get::<CopyState>().unwrap().ranged {
                for p in std::iter::once(b.actors()[t].tile()).chain(neighbours(b, t)) {
                    split_onto(b, o, t, p, token.life);
                }
            }
        }
        let f = field(b, o);
        f.cast += 1;
        let seq = f.cast;
        b.schedule_periodic(Cadence::delayed(c.interval), Some(o), move |b| {
            if !b.actors()[o].active || field(b, o).cast != seq {
                return false;
            }
            pulse(b, o);
            true
        });
    }
}
fn split_on_attack(b: &mut Battle, t: usize, c: Manifold) {
    if c.clone_of.is_some() || !state(b, t).ranged {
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
    if let Some(p) = split_tile(b, o, t) {
        split_onto(b, o, t, p, c.life);
    }
}

fn robbed_key(t: usize) -> String {
    format!("mlyss:robbed:{t}")
}

fn apply_loss(b: &mut Battle, t: usize, j: usize, [atk, def]: [f64; 2]) {
    let mut buff = Buff::new(&robbed_key(t), json!({"atkFlat":-atk,"defFlat":-def}));
    buff.source = Some(t);
    b.actor_mut(j).put(buff);
}

fn release_victims(b: &mut Battle, t: usize) {
    b.actor_mut(t).remove("mlyss:stolen");
    for ((j, deployment), _) in std::mem::take(&mut state(b, t).victims) {
        if b.actors()[j].deployment() == deployment {
            b.actor_mut(j).remove(&robbed_key(t));
        }
    }
}

fn steal(b: &mut Battle, t: usize, j: usize, c: Manifold) {
    let deployment = b.actors()[j].deployment();
    let m = state(b, t);
    if m.from.is_none() || m.ranged {
        return;
    }
    let loss = m.victims.entry((j, deployment)).or_default();
    let before = *loss;
    for i in 0..2 {
        loss[i] = (loss[i] + c.steal[i]).min(c.cap[i]);
        m.stolen[i] = (m.stolen[i] + (loss[i] - before[i])).min(c.cap[i]);
    }
    if before == *loss {
        return;
    }
    let loss = *loss;
    let [atk, def] = m.stolen;
    apply_loss(b, t, j, loss);
    b.actor_mut(t).put(Buff::new(
        "mlyss:stolen",
        json!({"atkFlat":atk,"defFlat":def}),
    ));
}
// Talent effects when a token is deployed.
fn deployed(b: &mut Battle, t: usize, o: usize, token: Manifold, c: Owner) {
    if let Some(src) = token.clone_of {
        copy_into(b, t, src, 1., true);
        if b.actors()[o].active {
            buff_manifold(b, o, t, c);
        }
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
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(cut) = b.roster_value(i, RHINE_COST) {
            let a = b.actor_mut(i);
            a.set_base_deployment_cost(a.base_deployment_cost() - cut);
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
                    b.end_skill(i);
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
                for j in 0..b.actors().len() {
                    let a = &b.actors()[j];
                    if a.summon_owner() == Some(o) && a.unit_config::<Manifold>().is_some() {
                        state(b, j).rises = false;
                        release_victims(b, j);
                    }
                }
                return;
            }
            if b.actors()[t].summon_owner() != Some(o) {
                return;
            }
            if reason != DeathReason::Killed || !b.actors()[o].alive {
                release_victims(b, t);
                return;
            }
            let Some(c) = b.actors()[t]
                .unit_config::<Manifold>()
                .copied()
                .filter(|c| c.clone_of.is_none())
            else {
                return;
            };
            if !b.actors()[t].uid().is_null() {
                state(b, t).rises = true;
                b.recover_token_after(t, c.respawn);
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
            f.pending = Some(Pending { tile, id, tries: 0, fallen: t });
            b.after_effect(c.respawn, false, move |b| restore(b, o, id));
        });
    b.hooks_mut()
        .on_damage_landing
        .on_owned(i, 0, false, |b, j, hit, _| {
            let Some(t) = hit.source else { return };
            if hit.is_attack() && !hit.off_target && b.actors()[j].alive && b.actors()[j].is_enemy()
                && b.actors()[t].alive && b.actors()[t].summon_owner() == b.hook_owner()
                && let Some(c) = b.actors()[t].unit_config::<Manifold>().copied()
            {
                steal(b, t, j, c);
            }
        });
    b.hooks_mut()
        .on_attack
        .on_owned(i, 0, false, |b, t, _, _, _| {
            if b.actors()[t].summon_owner() != b.hook_owner() {
                return;
            }
            if let Some(c) = b.actors()[t]
                .unit_config::<Manifold>()
                .copied()
                .filter(|_| b.actors()[t].alive)
            {
                split_on_attack(b, t, c);
            }
        });
    b.hooks_mut()
        .on_damage_taken
        .from_owned_sources(i, |b, owner, src| b.actors()[src].summon_owner() == Some(owner), 0, false, |b, j, d, _| {
            let Some(src) = d.source else { return };
            let o = b.hook_owner().unwrap();
            let a = &b.actors()[src];
            let c = *b.actors()[o].unit_config::<Owner>().unwrap();
            if a.summon_owner() == Some(o)
                && d.is_attack()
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
            .from_owned_sources(i, |b, owner, src| src == owner || b.actors()[src].summon_owner() == Some(owner), 0, false, |b, j, d, amount| {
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
                        erosion_buildup(src, amount * c.rider);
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
                    let mut hit = DamageEvent::classified(
                        Some(o),
                        DamageType::Elemental,
                        b.actors()[o].attack() * c.burst,
                        DamagePath::NotApplicable,
                        AttackType::Normal,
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
        .for_unit(i, |b, i, _| {
            let dt = b.dt();
            if let Some(c) = b.actors()[i]
                .unit_config::<Owner>()
                .copied()
                .filter(|c| c.mode == 1)
            {
                let f = field(b, i);
                let pulses = f.acc.advance_many(dt, Cadence::delayed(c.interval),(c.cap-f.paid).ceil() as usize);
                f.paid += pulses as f64;
                let add = pulses as f64*c.cost;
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
        b.set_reinforcement(o, Some(t));
        let block = b.actors()[t].unit_config::<Manifold>().unwrap().block;
        if !state(b, t).rises || state(b, t).from.is_none() {
            b.actor_mut(t).put(Buff::new("mlyss:block", json!({"blockCnt": block})));
        }
        if std::mem::take(&mut state(b, t).rises) {
            stand_up(b, t);
            return;
        }
        if b.actors()[t]
            .content
            .get::<CopyState>()
            .is_some_and(|s| s.from.is_some())
        {
            release_victims(b, t);
            b.actor_mut(t).remove("mlyss:steal");
            b.restore_combat_form(t);
        }
        *state(b, t) = CopyState::default();
        take_form(b, t);
    });
    if c.clone_of.is_none() {
        b.hooks_mut().on_before_skill_activate.on_owned(i, 0, false, |b, t, _, cancel| {
            if b.hook_owner() == Some(t)
                && b.actors()[t]
                    .summon_owner()
                    .is_none_or(|o| b.actors()[o].active || copy_target(b, t, o).is_none())
            {
                *cancel = true;
            }
        });
    }
    if c.guard != 1. {
        b.hooks_mut()
            .on_damage_hit
            .to_unit(i, 0, false, |b, t, d| {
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

fn erosion_buildup(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Element,
        amount,
        DamagePath::NotApplicable,
        AttackType::None,
    )
}

#[test]
fn erosion_buildup_classification() {
    let hit = erosion_buildup(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Element, DamagePath::NotApplicable, AttackType::None),
    );
}
