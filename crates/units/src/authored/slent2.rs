use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const SKILLS: &[&str] = &["skchr_slent2_1", "skchr_slent2_2", "skchr_slent2_3"];
const LAMP: &str = "token_10029_slent2_protrb";
const GRAVE: &str = "slent2:grave";
const X4: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];

#[derive(Debug, Clone, Copy)]
struct Shelter {
    base: f64,
    step: f64,
    min_hp: f64,
    scale: f64,
}
impl Shelter {
    fn from(bb: &Value) -> Self {
        Self {
            base: n(bb, "damage_resistance_base", 0.),
            step: n(bb, "hp_ratio", 0.01),
            min_hp: n(bb, "min_hp_ratio", 0.3),
            scale: n(bb, "resistance_scale", 0.),
        }
    }
    // Damage reduction grows by `scale` for each `step` of HP lost, down to `min_hp`, and is capped at 95%.
    fn value(self, hp: f64, scale: f64) -> f64 {
        let lost = (1. - hp).max(0.).min((1. - self.min_hp).max(0.));
        let steps = (lost / if self.step == 0. { 0.01 } else { self.step } + 1e-9).floor();
        (self.base * scale * (1. + self.scale * steps)).min(0.95)
    }
}
#[derive(Debug, Clone, Copy)]
struct Keeper {
    shelter: Shelter,
    mode: usize,
    talent_scale: f64,
    lamp_scale: f64,
    regen: f64,
    below: f64,
    max_hp: f64,
    barrier: f64,
    barrier_below: f64,
    duration: f64,
    uses: u32,
}
#[derive(Debug)]
struct Lamp {
    shelter: Shelter,
    scale: f64,
    grid: Vec<[i32; 2]>,
}
#[derive(Debug, Default)]
struct Memory {
    /// The battle's revision `previous` was worked out at.
    seen: Option<simcore_engine::engine::Revision>,
    regen: BTreeMap<usize, f64>,
    previous: BTreeSet<usize>,
    marked: BTreeSet<usize>,
    casts: u32,
    grave: bool,
    grave_order: BTreeMap<usize, u64>,
}

#[derive(Debug, Default)]
struct AuraSequence(u64);

// S3 enables the earliest attached aura on each recipient.
// Spending the protection leaves that aura in place until it detaches.
fn track_grave_aura(b: &mut Battle, owner: usize) {
    let mut order = std::mem::take(
        &mut b
            .actor_mut(owner)
            .content_mut()
            .get_or_default::<Memory>()
            .grave_order,
    );
    let a = &b.actors()[owner];
    if a.alive && !a.hidden {
        order.retain(|&j, _| b.actors()[j].alive && in_keys(b, owner, j));
        for j in b.ally_indices().collect::<Vec<_>>() {
            if b.actors()[j].alive && in_keys(b, owner, j) {
                order.entry(j).or_insert_with(|| {
                    let seq = b.content_mut().get_or_default::<AuraSequence>();
                    seq.0 += 1;
                    seq.0
                });
            }
        }
    } else {
        order.clear();
    }
    b.actor_mut(owner)
        .content_mut()
        .get_or_default::<Memory>()
        .grave_order = order;
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"];
    let t2 = &t[1]["bb"];
    let m = &d["moduleTalents"];
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))? + 1;
    let count = n(tb, "attack@max_target", 1.).floor().max(1.) as usize;
    u.profile.max_targets = count;
    k.kind = SkillKind::Duration;
    k.ally_targets = Some(false);
    k.attack.enabled = true;
    k.attack.damage = Some(DamageType::Heal);
    k.attack.heal_count = Some(count);
    k.attack.heal_scale = Some(n(tb, "heal_scale", 0.75));
    k.attack.projectile = Some(Projectile::None);
    if mode == 2 {
        push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
    } else {
        attack_bonus(k, bb);
    }
    u.kit_config = Some(std::sync::Arc::new(Keeper {
        shelter: Shelter::from(&t[0]["bb"]),
        mode,
        talent_scale: n(bb, "talent_scale", 1.),
        lamp_scale: n(bb, "damage_resistance_scale", 1.),
        regen: n(t2, "atk_to_hp_recovery_ratio", 0.),
        below: n(t2, "hp_ratio", 0.5),
        max_hp: n(m, "max_hp", 0.),
        barrier: n(m, "scale", 0.),
        barrier_below: n(m, "hp_ratio", 0.5),
        duration: n(bb, "grave_duration", 0.),
        uses: n(bb, "skill_max_trigger_time", 2.).floor().max(1.) as u32,
    }));
    u.board_token = Some(lamp_kit);
    Ok(())
}
fn lamp_kit(owner: &UnitContent, u: &mut UnitContent, raw: &Value) -> Result<bool, String> {
    if u.id != LAMP {
        return Ok(false);
    }
    let c = owner
        .kit_config
        .as_deref()
        .and_then(|v| v.downcast_ref::<Keeper>())
        .unwrap();
    let tal = raw["talents"].as_array().and_then(|v| {
        v.iter()
            .find(|t| t["bb"]["damage_resistance_base"].is_number())
    });
    let area = tal
        .and_then(|t| grid(&t["rangeGrid"]))
        .or_else(|| grid(&raw["rangeGrid"]))
        .unwrap_or_else(|| X4.to_vec());
    u.profile.no_attack = true;
    u.skill = None;
    u.kit_config = Some(std::sync::Arc::new(Lamp {
        shelter: tal.map_or(c.shelter, |t| Shelter::from(&t["bb"])),
        scale: n(&raw["skill"]["bb"], "damage_resistance_scale", c.lamp_scale),
        grid: area,
    }));
    Ok(true)
}
// Operators counted as 莱茵生命.
fn rhine(a: &simcore_engine::engine::Actor) -> bool {
    a.is_operator()
        && matches!(
            a.character_id(),
            Some(
                "char_128_plosis"
                    | "char_135_halo"
                    | "char_242_otter"
                    | "char_108_silent"
                    | "char_249_mlyss"
                    | "char_134_ifrit"
                    | "char_1047_halo2"
                    | "char_248_mgllan"
                    | "char_1031_slent2"
                    | "char_4212_nasti"
                    | "char_4048_doroth"
                    | "char_202_demkni"
            )
        )
}
fn in_keys(b: &Battle, owner: usize, j: usize) -> bool {
    let (r, c) = b.actors()[j].tile();
    b.actors()[owner]
        .range_keys()
        .contains(&((21 * r + c) as u16))
}
fn allies_on(b: &Battle, o: usize, grid: Option<&[[i32; 2]]>) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            !a.is_enemy()
                && !a.is_device()
                && a.alive
                && !a.hidden
                && (j == o || !a.flag(Flag::Isolated))
                && grid.map_or_else(|| in_keys(b, o, j), |g| b.inside_range(o, j, g))
        })
        .collect()
}
/// Each of `allies` is sheltered by `o` at the strength its HP asks for; the rest of `units` lose it.
fn protect(
    b: &mut Battle,
    o: usize,
    units: impl IntoIterator<Item = usize>,
    allies: &[usize],
    s: Shelter,
    scale: f64,
) {
    b.lease_protect(units, o, |b, j| {
        let a = &b.actors()[j];
        let share =
            if allies.contains(&j) { s.value(a.hp() / a.max_hp(), scale) } else { 0. };
        (share > 0.).then_some(share)
    });
}
// An operator that is already marked gets no second barrier.
fn give_barrier(b: &mut Battle, o: usize, j: usize, c: Keeper, damage: Option<&mut f64>) {
    if !b.actors()[j].is_operator()
        || !b
            .actor_mut(o)
            .content_mut()
            .get_or_default::<Memory>()
            .marked
            .insert(j)
    {
        return;
    }
    let mut cap = b.actors()[o].max_hp() * c.barrier * if rhine(&b.actors()[j]) { 2. } else { 1. };
    if let Some(d) = damage {
        let took = cap.min(*d);
        *d -= took;
        cap -= took;
    }
    if cap > 1e-6 {
        let mut v = Buff::new(&format!("slent2:barrier#{}", o + 1), Value::Null);
        v.set_absorption(cap);
        v.source = Some(o);
        b.actor_mut(j).put(v);
    }
}
fn regen_key(o: usize) -> String {
    format!("talent:slent2:regen#{}", o + 1)
}
fn talent_tick(b: &mut Battle, o: usize, c: Keeper) -> f64 {
    let active = b.actors()[o].alive && !b.actors()[o].hidden;
    let revision = b.revision();
    let memory = b.actor_mut(o).content_mut().get_or_default::<Memory>();
    let mut previous = std::mem::take(&mut memory.previous);
    // Until something moves, `previous` is who she covers and only their HP and the clocks matter.
    let seen = memory.seen.replace(revision);
    let moved = !b.unmoved(seen, revision);
    let allies = if !active {
        vec![]
    } else if moved {
        allies_on(b, o, None)
    } else {
        previous.iter().copied().collect()
    };
    let scale = if c.mode == 3 && b.actors()[o].active {
        if moved {
            track_grave_aura(b, o);
        }
        c.talent_scale
    } else {
        1.
    };
    let now = b.time();
    let owner_atk = b.actors()[o].attack();
    if moved {
        protect(b, o, 0..b.actors().len(), &allies, c.shelter, scale);
    } else {
        protect(b, o, allies.iter().copied(), &allies, c.shelter, scale);
    }
    if moved && c.max_hp > 0. {
        let all = 0..b.actors().len();
        b.lease_strongest_by(
            all,
            "slent2:maxhp",
            o,
            |b, j| {
                let mult = if rhine(&b.actors()[j]) { 2. } else { 1. };
                allies.contains(&j).then_some(c.max_hp * mult)
            },
            |_, _, v| json!({"hpPct":v}),
        );
    }
    for &j in &allies {
        let mult = if rhine(&b.actors()[j]) { 2. } else { 1. };
        let hp = b.actors()[j].hp() / b.actors()[j].max_hp();
        let m = b.actor_mut(o).content_mut().get_or_default::<Memory>();
        if c.regen > 0. && hp < c.below - 1e-9 {
            let at = m.regen.entry(j).or_insert(now + 1.);
            if now + 1e-9 >= *at {
                *at += 1.;
                let mut v = Buff::new(&regen_key(o), json!({"hpRegen":owner_atk*c.regen*mult}));
                v.source = Some(o);
                b.actor_mut(j).put(v);
            }
        } else if m.regen.remove(&j).is_some() {
            b.actor_mut(j).remove(&regen_key(o));
        }
        if c.barrier > 0. && !previous.contains(&j) && hp < c.barrier_below - 1e-9 {
            give_barrier(b, o, j, c, None);
        }
    }
    previous.clear();
    previous.extend(allies);
    let m = b.actor_mut(o).content_mut().get_or_default::<Memory>();
    let left: Vec<_> = m
        .regen
        .keys()
        .copied()
        .filter(|j| !previous.contains(j))
        .collect();
    m.previous = previous;
    for j in &left {
        m.regen.remove(j);
    }
    let next = m.regen.values().copied().fold(ON_CHANGE, f64::min);
    for j in left {
        b.actor_mut(j).remove(&regen_key(o));
    }
    next
}
fn withdraw_lamps(b: &mut Battle, o: usize) {
    b.clear_skill_summon_stock(o, LAMP);
    b.withdraw_owned_devices(o);
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Keeper>().copied() {
            b.hold_timed_aura(i, Watch::ANYONE | Watch::HEALTH, move |b, _| talent_tick(b, i, c));
        }
        if b.actors()[i].unit_config::<Lamp>().is_some() {
            b.hold_aura_on(i, Watch::ALLIES | Watch::HEALTH, move |b| {
                let a = &b.actors()[i];
                let c = a.unit_config::<Lamp>().unwrap();
                let up = a.alive && !a.hidden;
                let (s, v) = (c.shelter, c.scale);
                let js = if up { allies_on(b, i, Some(&c.grid)) } else { Vec::new() };
                protect(b, i, 0..b.actors().len(), &js, s, v);
            });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Keeper>().is_some() {
            let m = b.actor_mut(i).content_mut().get_or_default::<Memory>();
            m.marked.clear();
            m.previous.clear();
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Keeper>() {
            match c.mode {
                2 => {
                    if !b
                        .actors()
                        .iter()
                        .any(|a| a.summon_owner() == Some(i) && a.alive && a.key() == LAMP)
                    {
                        b.release_skill_summon(i, LAMP, 1);
                    }
                }
                3 => {
                    let m = b.actor_mut(i).content_mut().get_or_default::<Memory>();
                    m.casts += 1;
                    m.grave = true;
                    m.grave_order.clear();
                    track_grave_aura(b, i);
                }
                _ => {}
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Keeper>() {
            match c.mode {
                2 => withdraw_lamps(b, i),
                3 => b.actor_mut(i).content_mut().get_or_default::<Memory>().grave = false,
                _ => {}
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Keeper>().is_some() {
            withdraw_lamps(b, i);
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if b.actors()[i].unit_config::<Lamp>().is_some() {
            b.dock_skill_token(i);
        }
    });
    h.on_sp_gain.on(0, false, |b, i, sp, _, _| {
        let a = &b.actors()[i];
        if a.unit_config::<Keeper>().is_some_and(|c| {
            c.mode == 3 && !a.active && a.content.get::<Memory>().is_some_and(|m| m.casts >= c.uses)
        }) {
            *sp = 0.;
        }
    });
    h.on_hp_damage.on(100, false, |b, j, _, d| {
        if d.amount <= 0. || !b.actors()[j].is_operator() {
            return;
        }
        for o in 0..b.actors().len() {
            let a = &b.actors()[o];
            if let Some(c) = a
                .unit_config::<Keeper>()
                .copied()
                .filter(|c| c.barrier > 0. && a.alive && !a.hidden && in_keys(b, o, j))
            {
                if b.actors()[j].hp() - d.amount < b.actors()[j].max_hp() * c.barrier_below - 1e-9 {
                    give_barrier(b, o, j, c, Some(&mut d.amount));
                }
            }
        }
    });
    h.on_fatal.on(-101, false, |b, j, d, _, prevented| {
        let a = &b.actors()[j];
        if *prevented
            || !a.is_operator()
            || d.source == Some(j)
            || d.credit == Some(j)
            || a.flag(Flag::Undying)
        {
            return;
        }
        let first = b.ally_indices()
            .filter_map(|o| {
                let a = &b.actors()[o];
                let c = a.unit_config::<Keeper>()?;
                if c.mode != 3 || !a.alive || a.hidden || !a.active || !in_keys(b, o, j) {
                    return None;
                }
                let m = a.content.get::<Memory>()?;
                let order = m.grave_order.get(&j).copied().unwrap_or(u64::MAX);
                Some((order, o, m.grave, c.duration))
            })
            .min_by_key(|row| row.0);
        if let Some((_, o, true, duration)) = first {
            *prevented = true;
            b.actor_mut(o).content_mut().get_or_default::<Memory>().grave = false;
            let mut v = Buff::new(GRAVE, Value::Null);
            v.left = duration;
            v.flags = json!({"undying":true});
            v.source = Some(o);
            b.actor_mut(j).put(v);
        }
    });
    h.on_fatal.on(-99, false, |b, j, _, _, prevented| {
        if b.actors()[j].buffs().iter().any(|v| v.key == GRAVE) {
            *prevented = true;
        }
    });
}
