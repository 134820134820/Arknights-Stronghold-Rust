use super::*;
use simcore_engine::engine::{SpGainOptions, SpSource};
use serde_json::json;
use simcore_engine::engine::{Actor, Attr, Battle, Buff, BuffTicker, EnemyRelocation, Flag};
use simcore_model::{combat::StatusImmunity, grid::Tile};
use std::collections::{HashMap, HashSet};

pub(super) const SKILLS: &[&str] = &["skchr_shu_1", "skchr_shu_2", "skchr_shu_3"];
const SOW: &[[i32; 2]] = &[[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]]; // the tiles she sows
const FARM: &str = "talent:shu:farm";
const SUI: &[&str] = &[
    "char_2014_nian",
    "char_2015_dusk",
    "char_2023_ling",
    "char_2024_chyue",
    "char_2025_shu",
    "char_2026_yu",
    "char_2027_wang",
];

#[derive(Clone, Copy, Debug)]
struct Shu {
    mode: usize,
    regen: f64,
    protection: f64,
    farm_scale: f64,
    born: bool,
    heal_bonus: f64,
    heal_limit: f64,
    module_protection: f64,
    hp_bonus: f64,
    aspd_bonus: f64,
    season_atk: f64,
    sui_atk: f64,
    sui_sp: f64,
    sui_interval: f64,
    harvest_atk: f64,
    harvest_aspd: f64,
    harvest_limit: usize,
    far: f64,
}

#[derive(Debug, Default)]
struct Farm {
    sown: usize,
    tiles: HashSet<Tile>,
    marks: HashMap<usize, (Tile, Tile)>,
    fallback_heal: bool,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = SKILLS
        .iter()
        .position(|id| *id == s.id)
        .ok_or("invalid Shu skill")?;
    let b = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0];
    let farm = &t0["bb"];
    let seasons = &d["namedTalents"][1]["bb"];
    let module = &d["traitBb"];
    s.range = grid(&d["skill"]["rangeGrid"]);
    if mode != 1 {
        s.trigger_range = s.range.clone();
        s.trigger_allies = true;
        s.trigger_heal = Some(true);
    }
    s.kind = if mode == 0 {
        instant_kind(s.charges)
    } else {
        SkillKind::Duration
    };
    if mode != 2 {
        s.attack.enabled = true;
        s.attack.damage = Some(DamageType::Heal);
        s.attack.projectile = Some(Projectile::None);
    }
    if mode == 0 {
        s.attack.heal_hp_at_most = Some(0.5); // only allies at or below half HP
        s.attack.heal_scale = Some(n(b, "heal_scale", 1.));
    } else {
        push_mod(&mut s.mods, "atkPct", n(b, "atk", 0.));
        if mode == 1 {
            push_mod(&mut s.mods, "blockCnt", n(b, "block_cnt", 0.));
            bat_layered(&d["skill"], &mut s.mods, bat_mod(n(b, "base_attack_time", 0.), u.stats.bat, false));
            s.max_targets = Some(n(b, "attack@max_target", 2.).floor().max(1.) as usize);
        }
    }
    u.kit_config = Some(std::sync::Arc::new(Shu {
        mode,
        regen: n(farm, "hp_recovery_per_sec", 0.),
        protection: n(farm, "damage_resistance", 0.),
        farm_scale: n(b, "extra_extend_scale", 1.),
        born: t0["bbStr"]["born_range_id"] == "0-1",
        heal_bonus: n(module, "heal_scale", 1.),
        heal_limit: n(module, "hp_ratio", 0.),
        module_protection: n(module, "damage_resistance", 0.),
        hp_bonus: n(seasons, "max_hp", 0.),
        aspd_bonus: n(seasons, "attack_speed", 0.),
        season_atk: n(&d["moduleTalents"], "atk", 0.),
        sui_atk: n(seasons, "atk", 0.),
        sui_sp: n(seasons, "sp", 0.),
        sui_interval: n(seasons, "interval", 0.),
        harvest_atk: n(b, "e_atk", 0.),
        harvest_aspd: n(b, "e_attack_speed", 0.),
        harvest_limit: n(b, "e_max_stack_cnt", 1.).floor().max(1.) as usize,
        far: n(b, "max_distance", 4.).max(1.),
    }));
    Ok(())
}

fn cfg(b: &Battle, i: usize) -> Option<Shu> {
    b.actors()[i].unit_config::<Shu>().copied()
}
fn up(a: &Actor) -> bool {
    a.alive && !a.hidden
}

fn add_buff(b: &mut Battle, source: usize, target: usize, key: &str, mods: Value, left: f64) {
    let mut f = Buff::new(key, mods);
    f.left = left;
    f.source = Some(source);
    b.actor_mut(target).put(f);
}

// Sown tiles give allies regeneration and protection. The protection is shared between sources: the
// strongest one counts.
fn farm(b: &mut Battle, i: usize, c: Shu) {
    let unit = &b.actors()[i];
    let on = up(unit);
    let Some(state) = unit.content().get::<Farm>() else {
        return;
    };
    let scale = if c.mode == 1 && unit.active {
        c.farm_scale
    } else {
        1.
    };
    let hp = c.regen * scale;
    let protection = c.protection * scale;
    let targets: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| {
            (on && !a.is_enemy()
                && up(a)
                && !a.is_device()
                && state.tiles.contains(&a.tile())
                && (j == i || !a.is_isolated()))
            .then_some(j)
        })
        .collect();
    if c.regen > 0. {
        b.lease_on(&targets, FARM, i, hp, || json!({"hpRegen": hp}));
    }
    if c.protection > 0. {
        let all = 0..b.actors().len();
        b.lease_protect(all, i, |_, j| targets.contains(&j).then_some(protection));
    }
}

// Sows the tiles inside the map that can be deployed on or walked through.
fn sow(b: &mut Battle, i: usize, c: Shu, (r, col): Tile, area: &[[i32; 2]]) {
    let available: Vec<_> = area
        .iter()
        .map(|&[dr, dc]| (r + dr, col + dc))
        .filter(|&p| b.battlefield().buildable(p) || b.battlefield().passable(p))
        .collect();
    let tiles = &mut b.actor_mut(i).content_mut().get_or_default::<Farm>().tiles;
    let mut changed = false;
    for p in available {
        changed |= tiles.insert(p);
    }
    if changed {
        farm(b, i, c);
    }
}

fn squad(b: &Battle, owner: usize) -> impl Iterator<Item = (usize, &Actor)> {
    let seat = b.actors()[owner].field_seat();
    b.deployment_members(true)
        .filter(move |(_, a)| a.field_seat() == seat)
}

fn sui_ready(b: &Battle, owner: usize) -> bool {
    // Needs four 岁 operators in the squad, the reserve included.
    squad(b, owner)
        .filter(|(_, a)| a.character_id().is_some_and(|id| SUI.contains(&id)))
        .count()
        >= 4
}

// 天有四时: depends on the professions on the field, counted again on the farm timer.
fn seasons(b: &mut Battle, i: usize, c: Shu) {
    let on = up(&b.actors()[i]);
    let mut by_profession = HashMap::<&str, usize>::new();
    let deployed: Vec<_> = b
        .deployment_members(false)
        // Characters placed by the map count toward the professions too; they are not summons.
        .chain(
            b.actors()
                .iter()
                .enumerate()
                .filter(|(_, a)| a.is_map_unit() && a.alive),
        )
        .filter_map(|(j, a)| {
            if a.hidden {
                return None;
            }
            *by_profession
                .entry(a.profession().unwrap_or("?"))
                .or_default() += 1;
            Some(j)
        })
        .collect();
    let many = by_profession.len() >= 3; // three different professions
    let same = by_profession.values().any(|&n| n >= 3);
    let atk = c.season_atk > 0.
        && usize::from(many) + usize::from(same) + usize::from(sui_ready(b, i)) >= 2;
    for (key, stat, bonus, on) in [
        ("talent:shu:seasons:hp", "hpPct", c.hp_bonus, on && many),
        ("talent:shu:seasons:aspd", "aspd", c.aspd_bonus, on && same),
        ("talent:shu:seasons:atk", "atkPct", c.season_atk, on && atk),
    ] {
        if bonus != 0. {
            let targets = if on { deployed.as_slice() } else { &[] };
            b.lease_on(targets, key, i, bonus, || json!({(stat): bonus}));
        }
    }
}

fn sui_tick(b: &mut Battle, target: usize, f: &Buff) {
    if let Some(source) = f.source.and_then(|i| cfg(b, i)) {
        b.gain_skill_points(target, source.sui_sp, SpSource::Talent, SpGainOptions::default());
    }
}

fn sui_deploy(b: &mut Battle, owner: usize, target: usize, c: Shu) {
    if c.sui_sp <= 0. || c.sui_interval <= 0. {
        return;
    }
    let mut f = Buff::new("talent:shu:suiSp", Value::Null);
    f.source = Some(owner);
    f.ticker = Some(BuffTicker {
        interval: c.sui_interval,
        acc: 0.,
        data: 0.,
        tick: sui_tick,
    });
    b.actor_mut(target).put(f);
}

/// 矩兽, the one enemy her farm cannot fetch.
const UNBLINKABLE: &str = "enemy_2124_dyjsfg";

#[derive(Debug, Default)]
struct SuiMembers(Vec<usize>);

fn install_sui(b: &mut Battle, owner: usize) {
    cover_sui(b, owner);
    // A piece that joins mid-fight takes the talent, and may be the fourth Sui.
    b.hooks_mut().install_unit.on_owned(owner, 0, false, |b, target| {
        let owner = b.hook_owner().unwrap();
        if b.actors()[target].is_operator() && b.actors()[target].field_seat() == b.actors()[owner].field_seat() {
            cover_sui(b, owner);
        }
    });
    b.hooks_mut().on_deploy.on_owned(owner, 0, false, |b, target, _| {
        let owner = b.hook_owner().unwrap();
        if b.actors()[owner]
            .content()
            .get::<SuiMembers>()
            .is_some_and(|members| members.0.contains(&target))
        {
            sui_deploy(b, owner, target, cfg(b, owner).unwrap());
        }
    });
}

/// Give the talent to the squad's operators who do not have it yet, once four Sui are in the squad.
fn cover_sui(b: &mut Battle, owner: usize) {
    if !sui_ready(b, owner) {
        return;
    }
    let c = cfg(b, owner).unwrap();
    let mut members = std::mem::take(b.actor_mut(owner).content_mut().get_or_default::<SuiMembers>()).0;
    let joining: Vec<_> = squad(b, owner).map(|(i, _)| i).filter(|i| !members.contains(i)).collect();
    for &i in &joining {
        if c.sui_atk != 0. {
            let mut f = Buff::new("talent:shu:sui", json!({"atkPct": c.sui_atk}));
            f.persist = true;
            f.source = Some(owner);
            b.actor_mut(i).put(f);
        }
        if up(&b.actors()[i]) {
            sui_deploy(b, owner, i, c);
        }
    }
    members.extend(joining);
    b.actor_mut(owner).content_mut().insert(SuiMembers(members));
}

/// S3: the operators in her range gain ATK and ASPD for every enemy on sown tiles.
fn hold_harvest(b: &mut Battle, i: usize, c: Shu) {
    let a = &b.actors()[i];
    let sown = a.content().get::<Farm>().map_or(0, |s| s.sown);
    let stacks = if up(a) && a.active { sown as f64 } else { 0. };
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        "skill:shu:harvest",
        i,
        stacks,
        |b, j| {
            let a = &b.actors()[j];
            stacks > 0. && a.is_operator() && up(a) && b.body_in_current_range(i, j)
        },
        |_, _| json!({"atkPct": c.harvest_atk * stacks, "aspd": c.harvest_aspd * stacks}),
    );
}

// S3: marks ground enemies that enter sown tiles, and teleports them back once they have moved far enough.
fn harvest(b: &mut Battle, i: usize, c: Shu) {
    if !up(&b.actors()[i]) {
        return;
    }
    let mut state = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Farm>());
    let mut sown_count = 0;
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.is_enemy() {
            continue;
        }
        if !up(a) {
            state.marks.remove(&j);
            continue;
        }
        let p = a.tile();
        let on_sown = !a.is_flying() && state.tiles.contains(&p);
        sown_count += usize::from(on_sown);
        if let Some((origin, last)) = state.marks.get_mut(&j) {
            if p == *last {
                continue;
            }
            *last = p;
            // Immune to being moved by the farm.
            let a = &b.actors()[j];
            if f64::from((p.0 - origin.0).abs() + (p.1 - origin.1).abs()) >= c.far - 1e-9
                && !a.enemy_immune(StatusImmunity::Teleport)
                && a.key() != UNBLINKABLE
            {
                b.relocate_enemy(j, *origin, EnemyRelocation::AnyEnemy);
                *last = *origin;
            }
        } else if on_sown {
            state.marks.insert(j, (p, p));
        }
    }
    state.sown = sown_count.min(c.harvest_limit);
    b.actor_mut(i).content_mut().insert(state);
    let a = &b.actors()[i];
    if a.attack_cooldown() <= 0.
        && a.can_act()
        && !a.flag(Flag::Disarm)
        && b.attack_range_candidates(i).is_empty()
        && b.ally_targets_in_keys(i, a.range_keys()).is_empty()
        && let Some(j) = b.lowest_hp_ally_in_range(i)
    {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Farm>()
            .fallback_heal = true;
        // the fallback heal is the attack ability's cast (begin_attack; the attack hooks read fallback_heal at the
        // cast, so the stored profile is the heal one)
        b.begin_attack(i, &[j]);
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Farm>()
            .fallback_heal = false;
    }
}

pub(super) fn install(h: &mut Hooks) {
    // 百谷长青: healing an ally sows tiles; regeneration does not.
    h.on_heal.on(-20, false, |b, i, j, amount, opts| {
        let Some(i) = i else { return };
        if let Some(c) = cfg(b, i).filter(|_| {
            up(&b.actors()[i])
                && up(&b.actors()[j])
                && !b.actors()[j].device
                && !opts.regen
                && *amount > 0.
        }) {
            sow(b, i, c, b.actors()[j].tile(), SOW);
        }
    });
    // Module: heals on low-HP allies are stronger. This runs before the sowing listener above.
    h.on_heal.on(0, false, |b, i, j, amount, opts| {
        let Some(i) = i else { return };
        if let Some(c) = cfg(b, i).filter(|c| !opts.regen && c.heal_limit > 0.)
            && b.actors()[j].hp_ratio() <= c.heal_limit + 1e-9
        {
            *amount *= c.heal_bonus;
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = cfg(b, i) {
            b.actor_mut(i).content_mut().insert(Farm::default());
            if c.born {
                sow(b, i, c, b.actors()[i].tile(), &[[0, 0]]);
            }
            if c.module_protection > 0. {
                add_buff(
                    b,
                    i,
                    i,
                    "shu:gua-y",
                    json!({"dmgTakenMul": 1. - c.module_protection}),
                    f64::INFINITY,
                );
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if cfg(b, i).is_none() {
            return;
        }
        b.actor_mut(i).content_mut().insert(Farm::default());
        for j in 0..b.actors().len() {
            let a = b.actor_mut(j);
            if a.buffs()
                .iter()
                .any(|f| f.key == FARM && f.source == Some(i))
            {
                a.remove(FARM);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = cfg(b, i).filter(|c| c.mode == 1) {
            farm(b, i, c);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if let Some(c) = cfg(b, i) {
            if c.mode == 1 {
                farm(b, i, c);
            } else if c.mode == 2 {
                let state = b.actor_mut(i).content_mut().get_or_default::<Farm>();
                state.marks.clear();
                state.sown = 0;
            }
        }
    });
    h.on_skill_tick.on_kit::<Shu>(|b, i, _| {
        if let Some(c) = cfg(b, i).filter(|c| c.mode == 2) {
            harvest(b, i, c);
        }
    });
    // During S3 she can heal instead when there is no enemy to attack.
    h.on_before_attack.on(0, false, |b, i, _, _, p| {
        let a = &b.actors()[i];
        if !a.active || !cfg(b, i).is_some_and(|c| c.mode == 2) {
            return;
        }
        if a.content().get::<Farm>().is_some_and(|f| f.fallback_heal) {
            p.damage = DamageType::Heal;
            p.projectile = Projectile::None;
            p.splash_radius = 0.;
            p.hits = 1;
        }
    });
    // After an S3 attack on an enemy, and any deaths it caused, she also picks an injured ally.
    h.on_skill_attack_performed.on(0, false, |b, i, targets| {
        if !cfg(b, i).is_some_and(|c| c.mode == 2)
            || !targets.first().is_some_and(|&j| b.actors()[j].is_enemy())
        {
            return;
        }
        if let Some(j) = b.injured_allies_in_range(i).into_iter().find(|&j| j != i) {
            let a = &b.actors()[i];
            b.heal(i, j, a.attack() * a.mul(Attr::AtkScaleMul), false);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = cfg(b, i) {
            b.hold_aura(i, move |b| farm(b, i, c));
            b.hold_aura_on(i, Watch::ANYONE, move |b| seasons(b, i, c));
            if c.mode == 2 {
                b.hold_aura(i, move |b| hold_harvest(b, i, c));
            }
            if i >= b.operator_count() {
                install_sui(b, i);
            } else {
                b.hooks_mut().on_battle_start.on_owned(i, 0, true, |b| {
                    install_sui(b, b.hook_owner().unwrap());
                });
            }
        }
    });
}
