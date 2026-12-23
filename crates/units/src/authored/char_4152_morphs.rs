// Operator and summon skill implementation for char_4152_morphs.
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackPath, AttackType, Buff, BuffTicker, DamageEvent, DeathReason, Flag, InjuryReaction,
    InjurySettled,
};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

pub(super) const SKILLS: &[&str] = &["skchr_morphs_1", "skchr_morphs_2", "skchr_morphs_3"];
const TOKEN: &str = "token_10073_morphs_ghost";
const UPGRADE: &str = "morphs:upgrade";
const COMBO: &str = "morphs:combo";
const NIGHTMARE: &str = "nightmare";
const HAZARD: &str = "morphs:hazard";
const OVERLAP: &str = "morphs:overlap";
/// The 13 tiles within Manhattan distance 2 of the Carlton's own tile.
const X1: &[[i32; 2]] = &[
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

#[derive(Clone, Copy, Debug)]
struct Morphs {
    skill: usize,
    cap: usize,
    extra_cap: usize,
    block: f64,
    revive: f64,
    self_revive: f64,
    extra_revive: f64,
    backlash: f64,
    backlash_duration: f64,
    backlash_interval: f64,
    pen: f64,
    pen_cap: usize,
    module_attack: f64,
    spawn: usize,
    targets: usize,
    scale: f64,
    extra_scale: f64,
    stacks: usize,
    splash: f64,
    sleep_chance: f64,
    sleep: f64,
    wake: f64,
    transfer: f64,
    retain: f64,
}

type Tile = (i32, i32);

#[derive(Debug, Default)]
struct Host {
    queue: VecDeque<(Option<Tile>, bool)>,
    next_spawn: f64,
    stacks: usize,
    strike_scale: f64,
    next_check: f64,
}

#[derive(Debug, Default)]
struct Marks {
    penetration: BTreeMap<usize, usize>,
}

#[derive(Debug, Default)]
struct Carlton(usize);

/// The 噩梦 a sleeper carries. It counts the damage taken and wakes the sleeper on reaching the threshold.
/// The wake damage uses the stored ATK and lives on the victim, so it works after 莫菲丝 has fallen.
#[derive(Debug)]
struct Nightmare {
    source: usize,
    attack: f64,
    wake: f64,
    damage: f64,
    threshold: f64,
    wake_at: Option<f64>,
}

#[derive(Debug, Default)]
struct NightmareSlot(Option<Nightmare>);

/// The battle-wide listeners for 噩梦, installed once.
#[derive(Debug)]
struct NightmareListeners;

fn host(b: &mut Battle, i: usize) -> &mut Host {
    b.actor_mut(i).content_mut().get_or_default::<Host>()
}

fn config(b: &Battle, i: usize) -> Morphs {
    *b.actors()[i].unit_config::<Morphs>().unwrap()
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let skill_index = skill_index(SKILLS, &skill.id).unwrap();
    let bb = &d["skill"]["bb"];
    let first = &d["namedTalents"][0]["bb"];
    let second = &d["namedTalents"][1]["bb"];
    if !d["tokens"]
        .as_array()
        .is_some_and(|tokens| tokens.iter().any(|id| id == TOKEN))
        || !first.is_object()
        || !second.is_object()
    {
        return Err(format!("{} is missing Carlton's token or talents", unit.id));
    }
    unit.kit_config = Some(Rc::new(Morphs {
        skill: skill_index,
        cap: n(first, "max_token_cnt", 4.) as usize,
        extra_cap: n(bb, "talent@skill_token_cnt_add", 0.) as usize,
        block: n(first, "block_cnt", 1.),
        revive: n(first, "spawn_prob", 0.6),
        self_revive: n(first, "spawn_prob_morphs", 1.),
        extra_revive: n(bb, "talent@skill_spawn_prob", 0.),
        backlash: n(second, "damage_scale", 0.),
        backlash_duration: n(second, "damage_duration", 0.5),
        backlash_interval: n(second, "interval", 0.1),
        pen: n(second, "pen_per_stack", 0.),
        pen_cap: n(second, "morphs_t_2[penetrate].max_stack_cnt", 0.) as usize,
        module_attack: n(&d["traitBb"], "atk_scale", 1.),
        spawn: n(bb, "spawn_cnt_start", 0.) as usize,
        targets: n(bb, "attack@max_target", 1.) as usize,
        scale: n(
            bb,
            if skill_index == 0 {
                "base_atk_scale"
            } else {
                "attack@atk_scale"
            },
            1.,
        ),
        extra_scale: n(bb, "extra_atk_scale", 0.),
        stacks: n(bb, "max_stack_cnt", 0.) as usize,
        splash: n(bb, "attack@splash_atk_scale", 0.),
        sleep_chance: n(bb, "attack@sleep_prob", 0.),
        sleep: n(bb, "attack@sleep", 0.),
        wake: n(bb, "attack@wake_atk_scale", 0.),
        transfer: n(bb, "damage_ghost_scale", 0.),
        retain: 1. - n(bb, "damage_morphs_resistance", 0.),
    }));
    unit.install_owned_hooks = Some(install);
    // Selection and attack delivery are owned by the kit. Feed the complete candidate set to the selector.
    unit.profile.all_in_range = true;
    unit.profile.hit_sleep = true;
    skill.attack.enabled = true;
    match skill_index {
        0 => {
            skill.kind = instant_kind(skill.charges);
            skill.trigger_flying_in_skill_range = true;
        }
        1 => {
            attack_bonus(skill, bb);
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        _ => {
            attack_bonus(skill, bb);
            skill.range = grid(&d["skill"]["rangeGrid"]);
            skill.trigger_flying_in_skill_range = true;
        }
    }
    Ok(())
}

fn owns(b: &Battle, owner: usize, unit: usize) -> bool {
    let a = &b.actors()[unit];
    a.summon_owner() == Some(owner) && a.content().get::<Carlton>().is_some()
}

fn tokens(b: &Battle, owner: usize) -> impl Iterator<Item = usize> + '_ {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(move |(i, a)| (a.alive && owns(b, owner, i)).then_some(i))
}

fn blocked_by_token(b: &Battle, owner: usize, enemy: usize) -> bool {
    b.actors()[enemy]
        .blocker
        .is_some_and(|i| b.actors()[i].alive && owns(b, owner, i))
}

fn mode(b: &Battle, i: usize) -> Option<usize> {
    b.actors()[i].active.then(|| config(b, i).skill)
}

fn choose(b: &Battle, i: usize, targets: &mut Vec<usize>) {
    let m = mode(b, i);
    targets.retain(|&j| {
        if !b.actors()[j].is_enemy() {
            return m == Some(0) && owns(b, i, j);
        }
        let a = &b.actors()[j];
        let in_range = b.inside_range(i, j, &b.unit_range(i)) || blocked_by_token(b, i, j);
        (m.is_some() || !a.flag(Flag::Sleep)) && in_range
    });
    b.sort_enemy_targets(i, targets, None);
    match m {
        Some(0) => {
            for token in tokens(b, i) {
                if !targets.contains(&token) {
                    targets.push(token);
                }
            }
        }
        Some(1) => {
            targets.sort_by_key(|&j| {
                let a = &b.actors()[j];
                if a.buffs().iter().any(|buff| buff.key == NIGHTMARE) {
                    0
                } else if a.flag(Flag::Sleep) {
                    1
                } else {
                    2
                }
            });
            targets.truncate(config(b, i).targets);
        }
        Some(2) => targets.truncate(config(b, i).targets),
        _ => targets.truncate(1),
    }
}

fn request(b: &mut Battle, i: usize, tile: Option<Tile>, ignore_range: bool) {
    let now = b.time();
    let h = host(b, i);
    if h.queue.is_empty() {
        h.next_spawn = now + 0.1;
    }
    h.queue.push_back((tile, ignore_range));
}

fn tile_distance(a: Tile, b: Tile) -> i32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs()
}

fn layers(b: &Battle, i: usize) -> usize {
    b.actors()[i].content().get::<Carlton>().unwrap().0
}

fn set_layers(b: &mut Battle, i: usize, count: usize, block: f64) {
    let a = b.actor_mut(i);
    a.content_mut().insert(Carlton(count));
    if count == 0 {
        a.remove(UPGRADE);
    } else {
        a.put(Buff::new(UPGRADE, json!({"blockCnt":block * count as f64})));
    }
    a.set_full();
}

fn overlap(b: &mut Battle, i: usize, allow: bool) {
    let token = b.actor_mut(i);
    if allow {
        let mut buff = Buff::new(OVERLAP, Value::Null);
        buff.flags = json!({"deployOverlap":true});
        token.put(buff);
    } else {
        token.remove(OVERLAP);
    }
}

fn pick_tile(b: &mut Battle, i: usize, trigger: Option<Tile>, ignore_range: bool) -> Option<Tile> {
    let range: Vec<_> = b.tiles_in_grid(i, &b.unit_range(i)).collect();
    if let Some(tile) = trigger
        .filter(|tile| (ignore_range || range.contains(tile)) && b.free_ground_summon_tile(*tile))
    {
        return Some(tile);
    }
    let mut candidates: Vec<_> = range
        .into_iter()
        .filter(|&tile| b.free_ground_summon_tile(tile))
        .collect();
    b.shuffle_tiles(&mut candidates);
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .filter(|a| a.alive && a.is_enemy() && !a.hidden)
        .collect();
    if let Some(&occupied) = candidates
        .iter()
        .find(|&&tile| enemies.iter().any(|a| a.tile() == tile))
    {
        return Some(occupied);
    }
    let nearest = |(row, col): Tile| {
        enemies
            .iter()
            .map(|a| {
                let (x, y) = a.position();
                (x - f64::from(col)).powi(2) + (y - f64::from(row)).powi(2)
            })
            .fold(f64::INFINITY, f64::min)
    };
    candidates
        .into_iter()
        .min_by(|&a, &b| nearest(a).total_cmp(&nearest(b)))
}

fn spawn_request(b: &mut Battle, i: usize, trigger: Option<Tile>, ignore_range: bool) {
    let c = config(b, i);
    let cap = c.cap + if mode(b, i).is_some() { c.extra_cap } else { 0 };
    if tokens(b, i).count() < cap
        && let Some(tile) = pick_tile(b, i, trigger, ignore_range)
        && let Some(token) = b.spawn_kit_token(i, TOKEN, tile, |token, _| {
            token.init_actor_state = Some(|state| state.insert(Carlton::default()));
            token.profile.hit_sleep = true;
            // The token cannot be healed for its whole life; only its own upgrade refill ignores this.
            token
                .initial_token_flags
                .after
                .push((COMBO, json!({"noHeal":true,"healFree":true})));
        })
    {
        if mode(b, i) == Some(2) {
            overlap(b, token, true);
        }
        return;
    }
    let selected = tokens(b, i).min_by_key(|&j| {
        let near = trigger.map_or(2, |tile| tile_distance(tile, b.actors()[j].tile()).min(2));
        (layers(b, j), near, j)
    });
    // The upgrade has a single layer: upgrading an upgraded Carlton again only refills its HP.
    if let Some(j) = selected {
        set_layers(b, j, (layers(b, j) + 1).min(1), c.block);
    }
}

fn ring(b: &Battle, at: (f64, f64), radius: f64) -> Vec<usize> {
    let mut foes = b.foes_in_collider_radius(at, radius);
    foes.retain(|&j| b.actors()[j].body_near(at.0, at.1, radius));
    foes
}

fn arts(
    b: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    (kind, off_target): (AttackType, bool),
    path: Option<AttackPath>,
    skill: bool,
) {
    let mut hit = DamageEvent::new(Some(source), DamageType::Arts, amount);
    hit.attack_type = kind;
    hit.off_target = off_target;
    hit.path = path;
    hit.is_attack = path.is_some();
    hit.is_skill = skill;
    hit.ignore_sleep = true;
    b.deal_damage(target, hit);
}

fn strike(b: &mut Battle, i: usize, targets: &[usize], skill: bool) {
    let c = config(b, i);
    if skill && c.skill == 0 {
        let strength = host(b, i).strike_scale;
        for &j in targets {
            arts(
                b,
                i,
                j,
                b.actors()[i].attack() * strength,
                (AttackType::Normal, false),
                Some(AttackPath::Melee),
                true,
            );
        }
        return;
    }
    let s3 = skill && c.skill == 2;
    let at = b.actors()[i].position();
    for &j in targets {
        b.projectile_from(i, at, j, 12., s3, move |b, target, x, y| {
            let atk = b.actors()[i].attack();
            if let Some(target) = target {
                if skill || !b.actors()[target].flag(Flag::Sleep) {
                    arts(
                        b,
                        i,
                        target,
                        atk * if s3 { c.scale } else { 1. },
                        (AttackType::Normal, false),
                        Some(AttackPath::Ranged),
                        skill,
                    );
                }
            }
            if s3 {
                for j in b.foes_in_collider_radius((x, y), 1.5)
                    .into_iter()
                    .filter(|&j| Some(j) != target)
                {
                    arts(
                        b,
                        i,
                        j,
                        atk * c.splash,
                        (AttackType::Normal, true),
                        Some(AttackPath::Ranged),
                        true,
                    );
                }
                let nearby: Vec<_> = tokens(b, i)
                    .filter(|&j| b.actors()[j].overlaps_circle(x, y, 1.5))
                    .collect();
                for j in nearby {
                    arts(
                        b,
                        i,
                        j,
                        atk * c.splash,
                        (AttackType::Normal, true),
                        Some(AttackPath::Ranged),
                        true,
                    );
                }
            }
        });
    }
}

/// The crash picks one enemy at random, flying or ground, sleepers included, among those on the 13 tiles
/// around the Carlton. The talent's `range_radius` plays no part.
fn crash_targets(b: &Battle, token: usize, at: (f64, f64)) -> Vec<usize> {
    let mut foes = b.foes_in_collider_radius(at, 3.5);
    foes.retain(|&j| b.inside_range(token, j, X1));
    foes
}

fn loss(b: &mut Battle, i: usize, token: usize, count: usize, killer: Option<usize>, died: bool) {
    if !b.actors()[i].alive {
        return;
    }
    let c = config(b, i);
    let h = host(b, i);
    h.stacks = (h.stacks + count).min(c.stacks);
    let (at, tile) = (b.actors()[token].position(), b.actors()[token].tile());
    for _ in 0..count {
        if mode(b, i) == Some(2) && b.rng_draw() < c.extra_revive {
            request(b, i, None, false);
        }
        let revive = if killer == Some(i) {
            c.self_revive
        } else {
            c.revive
        };
        if b.rng_draw() < revive {
            request(b, i, died.then_some(tile), false);
        }
        let enemies = crash_targets(b, token, at);
        if !enemies.is_empty() {
            let target = enemies[(b.rng_draw() * enemies.len() as f64) as usize];
            b.projectile_from(token, at, target, 3., false, move |b, target, _, _| {
                if let Some(j) = target.filter(|_| b.actors()[i].alive) {
                    let mut buff = Buff::new(HAZARD, Value::Null);
                    buff.source = Some(i);
                    buff.left = c.backlash_duration;
                    buff.ticker = Some(BuffTicker {
                        interval: c.backlash_interval,
                        acc: 0.,
                        data: 0.,
                        tick: backlash,
                    });
                    b.actor_mut(j).put(buff);
                }
            });
        }
    }
}

fn backlash(b: &mut Battle, j: usize, buff: &Buff) {
    let i = buff.source.unwrap();
    if !b.actors()[i].alive {
        return;
    }
    let c = config(b, i);
    let mut hit = DamageEvent::new(
        Some(i),
        DamageType::Arts,
        b.actors()[i].attack() * c.backlash,
    );
    hit.attack_type = AttackType::Buff;
    hit.ignore_sleep = true;
    hit.tags.push(HAZARD);
    b.deal_damage(j, hit);
}

fn mark_pen(b: &mut Battle, i: usize, j: usize, cap: usize) {
    let mark = b
        .actor_mut(j)
        .content_mut()
        .get_or_default::<Marks>()
        .penetration
        .entry(i)
        .or_default();
    *mark = (*mark + 1).min(cap);
}

fn transfer(b: &mut Battle, i: usize, _: &DamageEvent, damage: &mut f64) -> Option<InjurySettled> {
    let chosen = tokens(b, i).min_by(|&a, &b2| {
        b.actors()[a]
            .current_hp()
            .total_cmp(&b.actors()[b2].current_hp())
    });
    if let Some(j) = chosen {
        let c = config(b, i);
        // Transferred damage has no source: a Carlton it fells was not felled by 莫菲丝, so it rolls
        // spawn_prob, not spawn_prob_morphs.
        b.lose_hp_credited(j, *damage * c.transfer, DamageType::True, None, None, &[]);
        *damage *= c.retain;
    }
    None
}

fn tick(b: &mut Battle, i: usize, now: f64) {
    if !b.actors()[i].alive {
        return;
    }
    b.set_extra_range(i, b.owned_summon_blocked_tiles(i));
    let h = host(b, i);
    if now + 1e-9 >= h.next_spawn {
        if let Some((tile, ignore_range)) = h.queue.pop_front() {
            h.next_spawn = now + 0.1;
            spawn_request(b, i, tile, ignore_range);
        }
    }
    if config(b, i).skill == 1 {
        nightmares(b, i, now);
    }
}

fn nightmare_mut(b: &mut Battle, j: usize) -> &mut Option<Nightmare> {
    &mut b.actor_mut(j).content_mut().get_or_default::<NightmareSlot>().0
}

/// Every 噩梦 on the field: wakes that are due explode, finished ones are dropped.
fn nightmare_wakes(b: &mut Battle, now: f64) {
    for j in 0..b.actors().len() {
        let Some(state) = b.actors()[j].content().get::<NightmareSlot>().and_then(|s| s.0.as_ref()) else {
            continue;
        };
        if let Some(at) = state.wake_at {
            if now + 1e-9 < at {
                continue;
            }
            let (source, amount) = (state.source, state.attack * state.wake);
            *nightmare_mut(b, j) = None;
            let point = b.actors()[j].position();
            for target in ring(b, point, 1.) {
                if b.actors()[target].flag(Flag::Sleep) {
                    continue;
                }
                arts(b, source, target, amount, (AttackType::Buff, false), None, true);
            }
        } else if !b.actors()[j].alive || !b.actors()[j].buffs().iter().any(|buff| buff.key == NIGHTMARE) {
            *nightmare_mut(b, j) = None;
        }
    }
}

fn install_nightmare_listeners(b: &mut Battle) {
    if b.content().get::<NightmareListeners>().is_some() {
        return;
    }
    b.content_mut().insert(NightmareListeners);
    let h = b.hooks_mut();
    h.on_tick.on(0, false, nightmare_wakes);
    h.on_damage_landing.on(0, false, |b, j, _, amount| {
        if amount <= 0. {
            return;
        }
        let counted = if b.actors()[j].flag(Flag::HitCount)
            || b.actors()[j].flag(Flag::HitCountArts)
            || b.is_fixed_device_enemy(j)
        {
            1.
        } else {
            amount
        };
        let now = b.time();
        let Some(state) = b
            .actor_mut(j)
            .content_mut()
            .get_mut::<NightmareSlot>()
            .and_then(|slot| slot.0.as_mut())
            .filter(|state| state.wake_at.is_none())
        else {
            return;
        };
        state.damage += counted;
        if state.damage >= state.threshold {
            state.wake_at = Some(now + 0.01);
            b.actor_mut(j).remove(NIGHTMARE);
        }
    });
}

fn nightmares(b: &mut Battle, i: usize, now: f64) {
    let active = mode(b, i) == Some(1);
    let c = config(b, i);
    let attack = b.actors()[i].attack();
    let h = host(b, i);
    let check = now + 1e-9 >= h.next_check;
    if check {
        h.next_check = now + 0.1;
    }
    if active && check {
        for j in 0..b.actors().len() {
            if let Some(state) = b
                .actor_mut(j)
                .content_mut()
                .get_mut::<NightmareSlot>()
                .and_then(|s| s.0.as_mut())
                .filter(|state| state.source == i && state.wake_at.is_none())
            {
                state.attack = attack;
            }
        }
    }
    if active && check {
        let sleeping: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(j, a)| {
                (a.alive
                    && !a.hidden
                    && a.is_enemy()
                    && a.flag(Flag::Sleep)
                    && !a.enemy_immune(StatusImmunity::Nightmare)
                    && !a.buffs().iter().any(|buff| buff.key == NIGHTMARE))
                .then_some(j)
            })
            .collect();
        for j in sleeping {
            let tile = b.actors()[j].tile();
            // Under nightmare the enemy cannot act, but it is not invulnerable and can be selected and
            // blocked. The sleep it came from ends, and no new one takes hold while the nightmare lasts.
            let mut buff = Buff::new(NIGHTMARE, Value::Null);
            buff.flags = json!({"stun":true,"sleepImmune":true});
            buff.left = 6.;
            b.actor_mut(j).remove("sleep");
            b.actor_mut(j).put(buff);
            let threshold = 0.4 * b.actors()[j].max_hp();
            *nightmare_mut(b, j) = Some(Nightmare {
                source: i,
                attack,
                wake: c.wake,
                damage: 0.,
                threshold,
                wake_at: None,
            });
            request(b, i, Some(tile), true);
        }
    }
}

fn install(b: &mut Battle, owner: usize) {
    let h = b.hooks_mut();
    h.on_tick
        .on_owned(owner, 0, false, move |b, now| tick(b, owner, now));
    h.on_select_attack_targets
        .on_owned(owner, 0, false, |b, i, targets| {
            if Some(i) == b.hook_owner() {
                choose(b, i, targets);
            }
        });
    h.on_before_attack
        .on_owned(owner, 0, false, |b, i, _, _, profile| {
            let owner = b.hook_owner().unwrap();
            if i == owner {
                profile.defer_hit = true;
            } else if owns(b, owner, i) {
                profile.hits += layers(b, i);
            }
        });
    h.on_attack
        .on_owned(owner, 0, false, move |b, i, targets, skill, _| {
            if i == owner {
                strike(b, i, targets, skill);
            }
        });
    h.on_skill_start.on_owned(owner, 0, false, |b, i, _| {
        if Some(i) != b.hook_owner() {
            return;
        }
        let c = config(b, i);
        match c.skill {
            0 => {
                let h = host(b, i);
                h.strike_scale =
                    c.scale * (1. + c.extra_scale * std::mem::take(&mut h.stacks) as f64);
                let mut targets = b.targets_filtered(i, false, false, false);
                choose(b, i, &mut targets);
                if !b.begin_attack(i, &targets) {
                    b.end_skill(i);
                }
            }
            2 => {
                let owned: Vec<_> = tokens(b, i).collect();
                for token in owned {
                    overlap(b, token, true);
                }
                for _ in 0..c.spawn {
                    request(b, i, None, false);
                }
                let mut buff = Buff::new("morphs:transfer", Value::Null);
                buff.injury.reaction = Some(InjuryReaction {
                    ready: |_, _, damage| {
                        matches!(damage.kind, DamageType::Phys | DamageType::Arts)
                    },
                    apply: transfer,
                });
                b.actor_mut(i).put(buff);
            }
            _ => {}
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if Some(i) == b.hook_owner() && config(b, i).skill == 2 {
            b.actor_mut(i).remove("morphs:transfer");
            let owned: Vec<_> = tokens(b, i).collect();
            for token in owned {
                overlap(b, token, false);
            }
        }
    });
    h.on_fatal
        .on_owned(owner, 0, false, |b, token, hit, _, prevented| {
            let owner = b.hook_owner().unwrap();
            if !*prevented && owns(b, owner, token) {
                let count = layers(b, token);
                if count > 0 {
                    *prevented = true;
                    set_layers(b, token, count - 1, config(b, owner).block);
                    loss(b, owner, token, 1, hit.source, false);
                }
            }
        });
    h.on_death_context
        .on_owned(owner, 0, false, |b, j, reason, killer, _| {
            let owner = b.hook_owner().unwrap();
            if j == owner {
                let owned: Vec<_> = tokens(b, owner).collect();
                for token in owned {
                    b.withdraw_token(token);
                }
                *host(b, owner) = Host::default();
            } else if reason == DeathReason::Killed && b.actors()[owner].alive {
                if owns(b, owner, j) {
                    loss(b, owner, j, 1 + layers(b, j), killer, true);
                } else if b.actors()[j].is_enemy() && b.inside_range(owner, j, &b.unit_range(owner))
                {
                    request(b, owner, Some(b.actors()[j].tile()), false);
                }
            }
        });
    h.on_damage_calculate
        .on_owned(owner, 0, false, |b, j, hit| {
            let owner = b.hook_owner().unwrap();
            if hit.source == Some(owner) && hit.kind == DamageType::Arts {
                let c = config(b, owner);
                if let Some(marks) = b.actors()[j].content().get::<Marks>() {
                    hit.res_ignore_flat +=
                        marks.penetration.get(&owner).copied().unwrap_or(0) as f64 * c.pen;
                }
                if hit.is_attack && blocked_by_token(b, owner, j) {
                    hit.amount *= c.module_attack;
                }
            }
        });
    h.on_damage_landing
        .on_owned(owner, 0, false, |b, j, hit, amount| {
            let owner = b.hook_owner().unwrap();
            if !b.actors()[owner].alive || !b.actors()[j].is_enemy() || amount <= 0. {
                return;
            }
            let c = config(b, owner);
            let carlton = hit.source.is_some_and(|i| owns(b, owner, i));
            if carlton || (hit.source == Some(owner) && hit.tags.contains(&HAZARD)) {
                mark_pen(b, owner, j, c.pen_cap);
            }
            if (carlton || hit.source == Some(owner))
                && mode(b, owner) == Some(1)
                && !b.actors()[j]
                    .buffs()
                    .iter()
                    .any(|buff| buff.key == NIGHTMARE)
                && b.rng_draw() < c.sleep_chance
            {
                b.status(owner, j, Status::Sleep, c.sleep);
            }
        });
    if config(b, owner).skill == 1 {
        install_nightmare_listeners(b);
    }
}
