use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{
    AttackType, Battle, Buff, Payload, PushDirection, UnitImpact, hooks::Hooks,
};
use std::rc::Rc;
#[path = "weedy_cannon.rs"]
mod cannon;

pub(super) const SKILLS: &[&str] = &["skchr_weedy_1", "skchr_weedy_2", "skchr_weedy_3"];
const S1: &str = "skchr_weedy_1";
const S2: &str = "skchr_weedy_2";
/// S2 splash radius.
const WATER_SPLASH: f64 = 0.9;
const S3: &str = "skchr_weedy_3";
/// S3 cannon splash radius.
const NITRO_SPLASH: f64 = 1.2;
const RUPTURE_KEY: &str = "weedy:rupture";
/// A displacement longer than this in one update deals no movement damage.
const RUPTURE_MAX_STEP: f64 = 4.0;

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    unit.board_token = Some(cannon::configure);
    unit.install_owned_hooks = Some(withdraw_tokens_on_exit);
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
        skill.attack.splash_radius = Some(WATER_SPLASH);
        skill.attack.hit_all_blocked = Some(false);
    }
    if skill.id == S1 {
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
    }
    unit.kit_config = Some(std::sync::Arc::new(Weedy {
        s1: skill.id == S1,
        s2_force: (skill.id == S2).then(|| n(bb, "base_force_level", 0.0)),
        stun: n(bb, "stun", 0.0),
        force: n(bb, "force", 0.0),
        atk_scale: n(bb, "atk_scale", 1.0),
        rupture: Rupture {
            source: None,
            per_tile: n(bb, "value", 0.0) * n(bb, "dist", 1.0),
            interval: Some(n(bb, "interval", 0.066))
                .filter(|v| *v > 0.0)
                .unwrap_or(0.066),
            x: 0.0,
            y: 0.0,
            moved: 0.0,
            acc: Beat::default(),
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
    /// S3 also triggers the cannons within this Manhattan distance.
    token_dist: f64,
}

/// 移动创伤 state on the enemy: the first application's source and per-tile damage stay.
#[derive(Clone, Copy, Debug, Default)]
struct Rupture {
    source: Option<Payload>,
    per_tile: f64,
    interval: f64,
    x: f64,
    y: f64,
    moved: f64,
    acc: Beat,
}

/// PUS-Y: blocked enemies counted right before the attack.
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
    let r = battle
        .actor_mut(e)
        .content_mut()
        .get_or_default::<Rupture>();
    r.moved += simcore_engine::math::hypot(x - r.x, y - r.y);
    r.x = x;
    r.y = y;
}

fn flush(battle: &mut Battle, e: usize) {
    let r = battle
        .actor_mut(e)
        .content_mut()
        .get_or_default::<Rupture>();
    let m = std::mem::take(&mut r.moved);
    let Some(src) = r.source else { return };
    let per = r.per_tile;
    if !(m > 1e-9) || m > RUPTURE_MAX_STEP || !battle.actors()[e].alive {
        return;
    }
    let mut damage = src.hit(
        battle, DamageType::True, m * per,
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    damage.tags = vec!["skill", "dot", RUPTURE_KEY];
    damage.is_skill = true;
    damage.can_dodge = false;
    battle.deal_damage(e, damage);
}

fn rupture_tick(battle: &mut Battle, e: usize, _: &Buff) {
    let dt = battle.dt();
    step(battle, e);
    let r = battle
        .actor_mut(e)
        .content_mut()
        .get_or_default::<Rupture>();
    if r.acc.advance(dt, Cadence::delayed(r.interval)) {
        flush(battle, e);
    }
}

fn rupture_expire(battle: &mut Battle, e: usize, _: &Buff) {
    step(battle, e);
    flush(battle, e);
}

fn rupture(battle: &mut Battle, src: Payload, e: usize, duration: f64, mut r: Rupture) {
    if !battle.actors()[e].alive || !(duration > 0.0) || !(r.per_tile > 0.0) {
        return;
    }
    let source = src.source(battle);
    let a = battle.actor_mut(e);
    let dt = a.dt();
    if let Some(mut b) = a.buffs().iter().find(|b| b.key == RUPTURE_KEY).cloned() {
        b.left = b.left.max(duration);
        a.put(b);
        return;
    }
    r.source = Some(src);
    (r.x, r.y) = (a.x, a.y);
    a.content_mut().insert(r);
    let mut b = Buff::new(RUPTURE_KEY, Value::Null);
    b.left = duration;
    b.source = source;
    b.ticker = Some(Cadence::delayed(dt).ticker(0.0, rupture_tick));
    b.on_expire = Some(rupture_expire);
    a.put(b);
}

// 液氮大炮 follows the target or its last position and hits within 1.2 tiles on arrival.
fn nitrogen_target(battle: &Battle, shooter: usize, c: &Weedy) -> Option<usize> {
    battle.grid_targets(shooter, &c.grid, false).first().copied()
}

/// Tiles per second.
const SHELL_SPEED: f64 = 8.;

fn nitrogen_shell(battle: &mut Battle, shooter: usize, c: &Weedy, force: f64, t: usize) {
    let from = battle.actors()[shooter].position();
    let c = c.clone();
    let shell = battle.payload(shooter);
    let shot = shell.fly_from(battle, from, t, SHELL_SPEED, true, move |b, _, x, y| {
        nitrogen_burst(b, shell, &c, force, (x, y))
    });
    // The cast lasts until the shell is gone.
    battle.cast_waits_for_shot(shooter, shot);
}

fn nitrogen_burst(
    battle: &mut Battle,
    shell: Payload,
    c: &Weedy,
    force: f64,
    (x, y): (f64, f64),
) {
    let amount = shell.attack(battle) * c.atk_scale;
    let victims = battle.foes_overlapping_circle((x, y), NITRO_SPLASH);
    for e in victims {
        if !battle.actors()[e].alive {
            continue;
        }
        let mut d = shell.hit(
            battle, DamageType::Arts, amount,
            DamagePath::Ranged,
            AttackType::Normal,
        );
        d.is_skill = true;
        d.tags = vec!["skill", "weedy:nitro"];
        battle.deal_damage(e, d);
        if !battle.actors()[e].alive {
            continue;
        }
        // before the push: the push's displacement counts
        rupture(battle, shell, e, c.duration, c.rupture);
        if let Some(shooter) = shell.source(battle) {
            battle.push_enemy(shooter, e, force, PushDirection::Facing, false);
        }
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
            .foes_overlapping_circle((x, y), WATER_SPLASH)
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
    hooks.on_skill_open.on(0, false, |b, i, k| {
        // S3 chooses its target and calls the cannons at the start of the cast.
        if k.id == S3 {
            if let Some(c) = config(b, i) {
                let target = nitrogen_target(b, i, &c);
                b.set_spell_targets(i, target.into_iter().collect());
                cannon::trigger_within(b, i, c.token_dist);
            }
        }
    });
    // The shell leaves on the spell if the target still lives.
    hooks.on_skill_spell.on(0, false, |b, i, k| {
        if k.id != S3 {
            return;
        }
        let Some(c) = config(b, i) else { return };
        let Some(t) = b
            .spell_targets(i)
            .first()
            .copied()
            .filter(|&t| b.actors()[t].alive)
        else {
            return;
        };
        let force = c.force + bonus(&c, b.actors()[i].blocked_count());
        nitrogen_shell(b, i, &c, force, t);
    });
    hooks.on_attack_hit.on(0, false, s1_hit);
    hooks.on_before_attack.on(100, false, |b, i, _, _, _| {
        if config(b, i).is_some_and(|c| c.block_force != 0.0) {
            let n = b.actors()[i].blocked_count();
            b.actor_mut(i).content_mut().get_or_default::<Blocked>().0 = Some(n);
        }
    });
    // Module X: a redeployment on a ranged tile gives a share of her cost back, at the end of the entrance.
    hooks.on_located.on(0, false, |b, i, initial| {
        let Some(c) = config(b, i) else { return };
        if c.refund > 0.0 && !initial && !b.low_ground(i) {
            b.add_dp(i, (c.cost * c.refund).floor());
        }
    });
}
