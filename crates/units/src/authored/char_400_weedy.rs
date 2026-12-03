use super::*;
use simcore_engine::engine::{
    Battle, Buff, BuffTicker, DT, DamageEvent, PushDirection, UnitImpact, hooks::Hooks,
};
use std::rc::Rc;
#[path = "weedy_cannon.rs"]
mod cannon;

pub(super) const SKILLS: &[&str] = &["skchr_weedy_1", "skchr_weedy_2", "skchr_weedy_3"];
const S1: &str = "skchr_weedy_1";
const S2: &str = "skchr_weedy_2";
/// PRTS S2 备注 "溅射范围为0.9半径".
const WATER_SPLASH: f64 = 0.9;
const S3: &str = "skchr_weedy_3";
/// PRTS S3 备注 "液氮炮溅射范围半径1.2".
const NITRO_SPLASH: f64 = 1.2;
const RUPTURE_KEY: &str = "weedy:rupture";
/// PRTS 移动创伤: an update whose distance difference is above this deals nothing.
const RUPTURE_MAX_STEP: f64 = 4.0;

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    unit.board_token = Some(cannon::configure);
    skill.kind = SkillKind::Instant;
    if skill.id == S2 {
        // 水炮模式: an endless SP_FULL toggle; one ranged shot with a 0.9 splash.
        skill.kind = SkillKind::Toggle;
        skill.rule = SkillTrigger::SpFull;
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.0));
        bat_layered(&d["skill"], &mut skill.mods, n(bb, "base_attack_time", 0.0));
        let extend = n(bb, "ability_range_forward_extend", 0.0);
        if extend != 0.0 {
            skill.range_extend = Some(extend as i32);
        }
        skill.max_targets = Some(1);
        skill.attack.enabled = true;
        skill.attack.projectile = Some(Projectile::Bomb);
        skill.attack.splash_radius = Some(WATER_SPLASH);
        skill.attack.hit_all_blocked = Some(false);
    }
    if skill.id == S1 {
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
    }
    unit.kit_config = Some(Rc::new(Weedy {
        s1: skill.id == S1,
        s2_force: (skill.id == S2).then(|| n(bb, "base_force_level", 0.0)),
        stun: n(bb, "stun", 0.0),
        force: n(bb, "force", 0.0),
        atk_scale: n(bb, "atk_scale", 1.0),
        rupture: Rupture {
            source: 0,
            per_tile: n(bb, "value", 0.0) * n(bb, "dist", 1.0),
            interval: Some(n(bb, "interval", 0.066))
                .filter(|v| *v > 0.0)
                .unwrap_or(0.066),
            x: 0.0,
            y: 0.0,
            moved: 0.0,
            acc: 0.0,
        },
        duration: n(bb, "duration", 0.0),
        grid: grid(&d["skill"]["rangeGrid"])
            .unwrap_or_else(|| vec![[0, 0], [0, 1], [0, 2], [0, 3], [0, 4]]),
        block_cnt: n(tb, "cnt", 0.0),
        block_force: n(tb, "base_force_level", 0.0),
        refund: n(tb, "value", 0.0),
        cost: unit.stats.cost,
        token_dist: n(bb, "dist", 1.0),
    }));
    Ok(())
}

#[derive(Clone, Debug)]
struct Weedy {
    s1: bool,
    s2_force: Option<f64>,
    stun: f64,
    force: f64,
    atk_scale: f64,
    rupture: Rupture,
    duration: f64,
    grid: Range,
    block_cnt: f64,
    block_force: f64,
    refund: f64,
    cost: f64,
    /// weedy_s_3[call_token_skill] (trigger_token_skill_within_range): the cannons within this Manhattan distance (bb dist)
    token_dist: f64,
}

/// 移动创伤 state on the enemy: the first application's source and per-tile damage stay.
#[derive(Clone, Copy, Debug, Default)]
struct Rupture {
    source: usize,
    per_tile: f64,
    interval: f64,
    x: f64,
    y: f64,
    moved: f64,
    acc: f64,
}

/// PUS-Y: blocked enemies counted at beforeAttack.
#[derive(Debug, Default)]
struct Blocked(Option<usize>);

fn config(battle: &Battle, i: usize) -> Option<Rc<Weedy>> {
    battle.actors()[i]
        .unit_config::<Weedy>()
        .map(|c| Rc::new(c.clone()))
}

fn bonus(c: &Weedy, blocked: usize) -> f64 {
    if c.block_force != 0.0 && c.block_cnt > 0.0 && blocked as f64 >= c.block_cnt {
        c.block_force
    } else {
        0.0
    }
}

fn step(battle: &mut Battle, e: usize) {
    let (x, y) = (battle.actors()[e].x, battle.actors()[e].y);
    let r = battle.actor_mut(e).content_mut().get_or_default::<Rupture>();
    r.moved += simcore_engine::math::hypot(x - r.x, y - r.y);
    r.x = x;
    r.y = y;
}

fn flush(battle: &mut Battle, e: usize) {
    let r = battle.actor_mut(e).content_mut().get_or_default::<Rupture>();
    let m = std::mem::take(&mut r.moved);
    let (src, per) = (r.source, r.per_tile);
    if !(m > 1e-9) || m > RUPTURE_MAX_STEP || !battle.actors()[e].alive {
        return;
    }
    let mut damage = DamageEvent::legacy(
        Some(src),
        DamageType::True,
        m * per,
        vec!["skill", "dot", RUPTURE_KEY],
    );

    damage.is_skill = true;
    damage.can_dodge = false;
    battle.deal_damage(e, damage);
}

fn rupture_tick(battle: &mut Battle, e: usize, _: &Buff) {
    step(battle, e);
    let r = battle.actor_mut(e).content_mut().get_or_default::<Rupture>();
    r.acc += DT;
    if r.acc + 1e-9 >= r.interval {
        r.acc -= r.interval;
        flush(battle, e);
    }
}

fn rupture_expire(battle: &mut Battle, e: usize, _: &Buff) {
    step(battle, e);
    flush(battle, e);
}

fn rupture(battle: &mut Battle, src: usize, e: usize, duration: f64, mut r: Rupture) {
    if !battle.actors()[e].alive || !(duration > 0.0) || !(r.per_tile > 0.0) {
        return;
    }
    let a = battle.actor_mut(e);
    if let Some(mut b) = a.buffs().iter().find(|b| b.key == RUPTURE_KEY).cloned() {
        b.left = b.left.max(duration);
        a.put(b);
        return;
    }
    r.source = src;
    (r.x, r.y) = (a.x, a.y);
    a.content_mut().insert(r);
    let mut b = Buff::new(RUPTURE_KEY, Value::Null);
    b.left = duration;
    b.source = Some(src);
    b.ticker = Some(BuffTicker {
        interval: DT,
        acc: 0.0,
        data: 0.0,
        tick: rupture_tick,
    });
    b.on_expire = Some(rupture_expire);
    a.put(b);
}

// S3 液氮大炮: the enemy of the 4-1 with the shortest remaining path, then every foe within 1.2.
fn nitrogen(battle: &mut Battle, shooter: usize, i: usize, c: &Weedy, force: f64) {
    let cands = battle.grid_targets(shooter, &c.grid, false);
    let mut target = None;
    let mut best = f64::INFINITY;
    for &e in &cands {
        let v = if shooter == i {
            battle.remaining(e)
        } else {
            let a = &battle.actors()[shooter];
            let t = &battle.actors()[e];
            simcore_engine::math::hypot(a.x - t.x, a.y - t.y)
        };
        if v < best - 1e-9 || ((v - best).abs() <= 1e-9 && target.is_some_and(|t| e < t)) {
            best = v;
            target = Some(e);
        }
    }
    let Some(t) = target else { return };
    let (x, y) = (battle.actors()[t].x, battle.actors()[t].y);
    let amount = battle.actors()[i].s.atk * c.atk_scale;

    let victims = battle.centre_foes_in_radius((x, y), NITRO_SPLASH);
    for e in victims {
        if !battle.actors()[e].alive {
            continue;
        }
        let mut d = DamageEvent::new(Some(i), DamageType::Arts, amount);
        d.is_skill = true;
        d.tags = vec!["skill", "weedy:nitro"];
        battle.deal_damage(e, d);
        if !battle.actors()[e].alive {
            continue;
        }
        // before the push: the push's displacement counts
        rupture(battle, i, e, c.duration, c.rupture);
        battle.push_enemy(shooter, e, force, PushDirection::Facing, false);
    }
}

// S1 炮管敲击: the skill attack stuns and pushes each target it hits.
fn s1_hit(battle: &mut Battle, i: usize, j: usize, impact: UnitImpact) {
    let Some(c) = config(battle, i).filter(|c| c.s1) else {
        return;
    };
    if !impact.is_skill() || !battle.actors()[j].alive || !battle.actors()[j].is_enemy() {
        return;
    }
    battle.status(i, j, Status::Stun, c.stun);
    let blocked = battle.actors()[i]
        .content
        .get::<Blocked>()
        .and_then(|b| b.0)
        .unwrap_or_else(|| battle.actors()[i].blocked_count());
    battle.push_enemy(
        i,
        j,
        c.force + bonus(&c, blocked),
        PushDirection::Facing,
        false,
    );
}

// S2: every enemy the shot hit (main, then splash) is pushed once the hit is resolved.
fn s2_hit(battle: &mut Battle, i: usize, j: usize, impact: UnitImpact) {
    let Some(c) = config(battle, i) else { return };
    let Some(f) = c.s2_force else { return };
    if !impact.is_skill() {
        return;
    }
    let (x, y) = (battle.actors()[j].x, battle.actors()[j].y);
    let mut hit = vec![j];
    hit.extend(
        battle
            .centre_foes_in_radius((x, y), WATER_SPLASH)
            .into_iter()
            .filter(|&e| e != j),
    );
    let blocked = battle.actors()[i]
        .content
        .get::<Blocked>()
        .and_then(|b| b.0)
        .unwrap_or_else(|| battle.actors()[i].blocked_count());
    let force = f + bonus(&c, blocked);
    for e in hit {
        if battle.actors()[e].alive && battle.actors()[e].is_enemy() {
            battle.push_enemy(i, e, force, PushDirection::Facing, false);
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    cannon::install(hooks);
    hooks.on_attack_hit.on(0, false, s2_hit);
    hooks
        .on_before_attack
        .on(0, false, |b, i, _, is_skill, profile| {
            if is_skill && config(b, i).is_some_and(|c| c.s2_force.is_some()) {
                profile.ranged = true;
            }
        });
    hooks.on_skill_open.on(0, false, |b, i, k| {
        if k.id == S3 {
            if let Some(c) = config(b, i) {
                nitrogen(
                    b,
                    i,
                    i,
                    &c,
                    c.force + bonus(&c, b.actors()[i].blocked_count()),
                );
                cannon::trigger_within(b, i, c.token_dist);
            }
        }
    });
    hooks.on_attack_hit.on(0, false, s1_hit);
    hooks.on_before_attack.on(100, false, |b, i, _, _, _| {
        if config(b, i).is_some_and(|c| c.block_force != 0.0) {
            let n = b.actors()[i].blocked_count();
            b.actor_mut(i).content_mut().get_or_default::<Blocked>().0 = Some(n);
        }
    });
    // PUS-X: a redeployment on a ranged tile gives value × her cost back.
    hooks.on_deploy.on(0, false, |b, i, initial| {
        let Some(c) = config(b, i) else { return };
        if c.refund > 0.0 && !initial && !b.low_ground(i) {
            b.add_dp(i, c.cost * c.refund);
        }
    });
}
