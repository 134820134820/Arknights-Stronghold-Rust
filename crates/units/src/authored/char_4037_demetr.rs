use simcore_engine::engine::{First, Schedule};
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::{
    engine::{Battle, Buff, DeathReason, Flag, TileCoverage, hooks::Hooks},
    grid::Tile,
};
use std::sync::LazyLock;

const S1: &str = "skchr_demetr_1";
const S2: &str = "skchr_demetr_2";
const S3: &str = "skchr_demetr_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const BOND: &str = "token_10065_demetr_dmtpos";
const MEANS: &str = "talent:demetr:means";
const STREET: &str = "talent:demetr:street";
const ASPD: &str = "trait:demetr:aspd";
const UNDEAD: &str = "skill:demetr:undeadable";
// Seconds she cannot fall after she returns.
const RETURN_UNDYING: f64 = 0.5;

#[derive(Debug, Clone, Copy)]
struct Means {
    pct: f64,
    cap: usize,
    skill_cap: usize,
    duration: f64,
}

#[derive(Debug, Clone, Copy)]
struct MeansStack {
    params: Means,
    count: usize,
    source: usize,
}

/// Each source tracks its own stacks and
/// duration of defense reduction on each enemy.
#[derive(Debug, Default, Clone)]
struct MeansStacks(Vec<MeansStack>);

#[derive(Debug, Clone)]
struct Demetr {
    means: Means,
    hp_hi: f64,
    hp_lo: f64,
    add_lo: f64,
    add_hi: f64,
    dodge: f64,
    dodge_decay: f64,
    dodge_ticks: usize,
    aspd: f64,
    aspd_hp: f64,
    area: Range,
    interval: f64,
    idle: f64,
    listen: f64,
    crit: f64,
    crit_scale: f64,
}

#[derive(Debug)]
struct Dash {
    home: Tile,
    bond: Option<usize>,
    next: Schedule,
    last_hit: Option<(usize, f64)>,
    retarget: bool,
    undead: bool,
}

#[derive(Debug, Default)]
struct DashState {
    current: Option<Dash>,
    grace_until: Option<f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let interval_key = "attack@demetr_s3[target_timer].interval";
    let interval = n(bb, interval_key, 0.5);
    let area = if skill.id == S3 {
        skill
            .trigger_range
            .clone()
            .ok_or("Demetr S3: missing target grid")?
    } else {
        Vec::new()
    };
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            // Both strikes of S1 apply Means.
            skill.attack.hits = Some(2);
        }
        S2 => {
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
            skill.max_targets = Some(n(bb, "attack@max_target", 3.).max(1.) as usize);
            skill.range = grid(&d["skill"]["rangeGrid"]);
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        S3 => {
            push_mod(
                &mut skill.mods,
                "atkPct",
                n(bb, "attack@demetr_s3[bonus].atk", 0.),
            );
            push_mod(
                &mut skill.mods,
                "aspd",
                n(bb, "attack@demetr_s3[bonus].attack_speed", 0.),
            );
        }
        _ => return Err(format!("Demetr skill {}", skill.id)),
    }
    unit.kit_config = Some(std::sync::Arc::new(Demetr {
        means: Means {
            pct: n(t0, "attack@def", 0.).abs(),
            cap: n(t0, "attack@limited_stack_cnt", 5.).max(1.) as usize,
            skill_cap: n(t0, "attack@s2_limited_stack_cnt", 8.).max(1.) as usize,
            duration: n(t0, "attack@def_dec_duration", 10.),
        },
        hp_hi: n(t0, "min_hp_ratio", 1.),
        hp_lo: n(t0, "max_hp_ratio", 0.2),
        add_lo: n(t0, "min_add_on_scale", 0.),
        add_hi: n(t0, "max_add_on_scale", 0.),
        dodge: n(t1, "init_prob", 0.),
        dodge_decay: n(t1, "dec_prob", 0.),
        dodge_ticks: n(t1, "trig_cnt", 0.).max(0.) as usize,
        aspd: n(tb, "attack_speed", 0.),
        aspd_hp: n(tb, "hp_ratio", 0.5),
        area,
        interval: n(&d["skillSteps"], interval_key, 0.5),
        idle: interval * n(bb, "attack@demetr_s3[target_timer].time_stack", 2.).max(1.),
        listen: n(bb, "attack@finish_listener_duration", 3.),
        crit: n(bb, "attack@demetr_s3[bonus].prob", 0.),
        crit_scale: n(bb, "attack@demetr_s3[bonus].prob_atk_scale", 1.),
    }));
    Ok(())
}

fn skill_on(b: &Battle, i: usize, id: &str) -> bool {
    let a = &b.actors()[i];
    a.active && a.skill_definition().is_some_and(|s| s.id == id)
}

fn parent_key(source: usize) -> String {
    format!("{MEANS}:from:{}", source + 1)
}

fn parent_left(a: &Actor, source: usize) -> Option<f64> {
    let key = parent_key(source);
    a.buffs()
        .iter()
        .find(|buff| buff.key == key)
        .map(|buff| buff.left)
        .filter(|&left| left > 0.)
}

fn parent_expired(b: &mut Battle, j: usize, _: &Buff) {
    sync_means(b, j);
}

// Each source builds its own defence
// reduction. Of all active reductions,
// only the strongest applies to the target.
fn sync_means(b: &mut Battle, j: usize) {
    let a = &b.actors()[j];
    let live: Vec<MeansStack> = a
        .content()
        .get::<MeansStacks>()
        .map(|s| {
            s.0.iter()
                .filter(|s| parent_left(a, s.source).is_some())
                .copied()
                .collect()
        })
        .unwrap_or_default();
    let mut strongest: Option<MeansStack> = None;
    for s in &live {
        if strongest.is_none_or(|t| s.params.pct * s.count as f64 > t.params.pct * t.count as f64) {
            strongest = Some(*s);
        }
    }
    let a = b.actor_mut(j);
    a.content_mut().insert(MeansStacks(live));
    let Some(top) = strongest else {
        a.remove(MEANS);
        return;
    };
    let mut buff = Buff::new(
        MEANS,
        json!({"defMul": (1. - top.params.pct * top.count as f64).max(0.)}),
    );
    // The parents carry the time; this one only shows the enabled cut.
    buff.left = f64::INFINITY;
    buff.source = Some(top.source);
    a.put(buff);
}

fn hold_sluggish(b: &mut Battle, source: usize) {
    let all = 0..b.actors().len();
    b.lease_timed_status(source, all, Status::Sluggish, |b, j| {
        let a = &b.actors()[j];
        a.alive
            && a.content().get::<MeansStacks>().is_some_and(|s| {
                s.0.iter().any(|s| s.source == source && s.count >= s.params.skill_cap)
            })
            && parent_left(a, source).is_some()
    });
}

fn apply_means(b: &mut Battle, i: usize, j: usize, params: Means) {
    sync_means(b, j);
    let old = b.actors()[j]
        .content()
        .get::<MeansStacks>()
        .and_then(|s| s.0.iter().find(|s| s.source == i))
        .map_or(0, |s| s.count);
    let cap = if skill_on(b, i, S2) {
        params.skill_cap
    } else {
        params.cap
    };
    let stack = MeansStack {
        params,
        count: old + usize::from(old < cap),
        source: i,
    };
    let a = b.actor_mut(j);
    let mut parent = Buff::new(&parent_key(i), Value::Null);
    parent.left = params.duration;
    parent.source = Some(i);
    parent.on_expire = Some(parent_expired);
    a.put(parent);
    let stacks = a.content_mut().get_or_default::<MeansStacks>();
    stacks.0.retain(|s| s.source != i);
    stacks.0.push(stack);
    sync_means(b, j);
    if stack.count >= params.skill_cap {
        hold_sluggish(b, i);
    }
}

/// Stacks over the usual cap last only while the skill that raised it does.
fn means_tick(b: &mut Battle) {
    for j in 0..b.actors().len() {
        if !b.actors()[j].alive {
            continue;
        }
        let Some(mut stacks) = b.actors()[j].content().get::<MeansStacks>().cloned() else {
            continue;
        };
        let mut changed = false;
        for s in &mut stacks.0 {
            if s.count > s.params.cap && !(b.actors()[s.source].alive && skill_on(b, s.source, S2))
            {
                s.count = s.params.cap;
                changed = true;
            }
        }
        if changed {
            b.actor_mut(j).content_mut().insert(stacks);
            sync_means(b, j);
        }
    }
    for i in b.ally_indices().collect::<Vec<_>>() {
        if b.actors()[i].unit_config::<Demetr>().is_some() {
            hold_sluggish(b, i);
        }
    }
}

fn set_street(b: &mut Battle, i: usize, probability: f64) {
    b.actor_mut(i).put(Buff::new(
        STREET,
        json!({"dodgePhys":probability,"dodgeArts":probability}),
    ));
}

fn deploy_street(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(cfg) = a.unit_config::<Demetr>().filter(|c| c.dodge > 0.) else {
        return;
    };
    let (mut probability, decay, mut remaining) = (cfg.dodge, cfg.dodge_decay, cfg.dodge_ticks);
    let deployment = a.deployment();
    set_street(b, i, probability);
    if decay > 0. && remaining > 0 {
        b.schedule_periodic(Cadence::delayed(1.), Some(i), move |b| {
            let a = &b.actors()[i];
            if !a.alive || a.deployment() != deployment {
                return false;
            }
            probability = (probability - decay).abs();
            set_street(b, i, probability);
            remaining -= 1;
            remaining > 0
        });
    }
}

fn refresh_aspd(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(cfg) = a.unit_config::<Demetr>().filter(|c| c.aspd != 0.) else {
        return;
    };
    let aspd = cfg.aspd;
    let wanted = a.alive && a.hp_ratio() + 1e-9 >= cfg.aspd_hp;
    let held = a.buffs().iter().any(|buff| buff.key == ASPD);
    if wanted && !held {
        b.actor_mut(i).put(Buff::new(ASPD, json!({"aspd":aspd})));
    } else if !wanted && held {
        b.actor_mut(i).remove(ASPD);
    }
}

fn dash_state(b: &mut Battle, i: usize) -> &mut DashState {
    b.actor_mut(i).content_mut().get_or_default::<DashState>()
}

fn move_to(b: &mut Battle, i: usize, dash: &mut Dash, tile: Tile) -> bool {
    if tile == dash.home
        && b.actors()[i].tile() != dash.home
        && let Some(bond) = dash.bond.take()
    {
        b.withdraw_token(bond);
    }
    if !b.move_redeploy(i, tile, false) {
        return false;
    }
    if tile != dash.home && !dash.bond.is_some_and(|j| b.actors()[j].alive) {
        // The stats of S3's bond.
        static BOND_ROW: LazyLock<UnitRow> = LazyLock::new(|| UnitRow::new(json!({
            "type":"token", "id":BOND, "charId":BOND, "name":"牵绊", "profession":"TOKEN",
            "position":"MELEE", "rangeGrid":[[0,0]], "attackKind":"melee", "dmgType":"phys",
            "projectile":"none", "canHitFly":false, "untargetable":false,
            "stats":{"maxHp":1000,"atk":100,"def":100,"res":0,"aspd":100,"bat":1,
                     "blockCnt":0,"cost":0,"respawnTime":70,"spRecovery":1,"tauntLevel":0,
                     "massLevel":0,"hpRecoveryPerSec":0}
        })));
        dash.bond = b.spawn_defined_token(
            i,
            &BOND_ROW,
            dash.home,
            simcore_engine::engine::SummonPlacement::Tile,
            |u, _| {
                u.profile.no_attack = true;
                u.initial_token_flags.after.extend([
                    (
                        "token:demetr:bond",
                        json!({"invulnerable":true,"isolated":true}),
                    ),
                    ("trait:untargetable", json!({"untargetable":true})),
                ]);
            },
        );
    }
    true
}

fn pick_target(b: &Battle, i: usize, dash: &Dash, cfg: &Demetr) -> Option<Tile> {
    let a = &b.actors()[i];
    let (r, c) = dash.home;
    // The search stays centred on the home tile, even after relocation.
    let tiles: Vec<_> = cfg
        .area
        .iter()
        .map(|&[dr, dc]| {
            let (dr, dc) = match a.dir.as_str() {
                "UP" => (dc, -dr),
                "LEFT" => (-dr, -dc),
                "DOWN" => (-dc, dr),
                _ => (dr, dc),
            };
            (r + dr, c + dc)
        })
        .collect();
    let mut targets = b.enemies_on_tiles(&tiles, TileCoverage::Collider, false);
    b.sort_enemy_targets(
        i,
        &mut targets,
        a.unit_content().and_then(|c| c.profile.priority),
    );
    targets.into_iter().find_map(|j| {
        let (x, y) = b.actors()[j].position();
        let tile = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        let occupied_by_bond = dash
            .bond
            .is_some_and(|k| b.actors()[k].alive && b.actors()[k].tile() == tile);
        let available = tile == a.tile() || occupied_by_bond || b.free_ground_summon_tile(tile);
        (available && b.low_at(x, y)).then_some(tile)
    })
}

fn fly_to(b: &mut Battle, i: usize, dash: &mut Dash, cfg: &Demetr) -> bool {
    let a = &b.actors()[i];
    if !a.alive || a.hidden || a.flag(Flag::Stun) || dash.undead {
        return false;
    }
    let Some(tile) = pick_target(b, i, dash, cfg) else {
        return false;
    };
    if !move_to(b, i, dash, tile) {
        return false;
    }
    dash.next = Cadence::new(cfg.interval, First::After(cfg.idle)).starting(b.time());
    true
}

fn start_dash(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(cfg) = a.unit_config::<Demetr>().cloned() else {
        return;
    };
    let tile = a.tile();
    let mut dash = Dash {
        home: tile,
        bond: None,
        next: Cadence::new(cfg.interval, First::After(cfg.idle)).starting(b.time()),
        last_hit: None,
        retarget: false,
        undead: false,
    };
    if !fly_to(b, i, &mut dash, &cfg) && b.actors()[i].alive {
        move_to(b, i, &mut dash, tile);
    }
    dash_state(b, i).current = Some(dash);
}

fn tick_dash(b: &mut Battle, i: usize) {
    let now = b.time();
    let Some(cfg) = b.actors()[i].unit_config::<Demetr>().cloned() else {
        return;
    };
    let Some(mut dash) = dash_state(b, i).current.take() else {
        return;
    };
    if !(std::mem::take(&mut dash.retarget) && fly_to(b, i, &mut dash, &cfg))
        && dash.next.due(now)
        && !fly_to(b, i, &mut dash, &cfg)
    {
        while dash.next.due(now) {}
    }
    dash_state(b, i).current = Some(dash);
}

fn finish_dash(b: &mut Battle, i: usize) {
    if b.actors()[i].unit_config::<Demetr>().is_none() {
        return;
    }
    let Some(dash) = dash_state(b, i).current.take() else {
        return;
    };
    let at_home = b.actors()[i].tile() == dash.home;
    let bond_up = dash.bond.is_some_and(|j| b.actors()[j].alive);
    b.actor_mut(i).remove(UNDEAD);
    if let Some(bond) = dash.bond {
        b.withdraw_token(bond);
    }
    if !b.actors()[i].alive {
        return;
    }
    if (at_home || bond_up) && b.move_redeploy(i, dash.home, true) {
        dash_state(b, i).grace_until = Some(b.time() + RETURN_UNDYING);
    } else {
        b.retreat(i, DeathReason::Retreat, false, false);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, false, |b| {
        if b.actors()
            .iter()
            .any(|a| a.unit_config::<Demetr>().is_some())
        {
            b.hooks_mut().on_tick.on(0, false, |b, _| means_tick(b));
        }
    });
    h.on_deploy.on(1, false, |b, i, _| {
        deploy_street(b, i);
        refresh_aspd(b, i);
    });
    h.on_battle_start.on(0, false, |b| {
        for i in b.initial_roster() {
            refresh_aspd(b, i);
        }
    });
    on_kit_tick::<Demetr>(h, |b, _, slots| {
        for &i in slots {
            refresh_aspd(b, i);
        }
    });
    h.on_damage_hit.from_kit::<Demetr>(10, false, |b, j, d| {
        if let Some(i) = d.source
            && let Some(cfg) = b.actors()[i].unit_config::<Demetr>()
            && cfg.means.pct > 0.
            && d.is_attack()
            && b.actors()[j].is_enemy()
            && b.actors()[j].alive
        {
            apply_means(b, i, j, cfg.means);
        }
    });
    h.on_damage_hit.from_kit::<Demetr>(0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let Some(cfg) = b.actors()[i].unit_config::<Demetr>() else {
            return;
        };
        if !b.actors()[j].is_enemy() {
            return;
        }
        let r = b.actors()[j].hp_ratio();
        let t = if cfg.hp_hi > cfg.hp_lo {
            ((cfg.hp_hi - r) / (cfg.hp_hi - cfg.hp_lo)).clamp(0., 1.)
        } else {
            f64::from(r <= cfg.hp_lo)
        };
        d.multiplier *= 1. + cfg.add_lo + (cfg.add_hi - cfg.add_lo) * t;
        let (probability, scale) = (cfg.crit, cfg.crit_scale);
        if skill_on(b, i, S3) {
            if probability > 0. && scale != 1. && b.rng_draw() < probability {
                d.amount *= scale;
            }
            if d.is_attack() {
                let now = b.time();
                if let Some(dash) = &mut dash_state(b, i).current {
                    dash.last_hit = Some((j, now));
                }
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S3 {
            start_dash(b, i);
        }
    });
    h.on_skill_tick.on_kit::<Demetr>(|b, i, skill| {
        if skill.id == S3 {
            tick_dash(b, i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, finish_dash);
    h.on_damaged.from_kit::<Demetr>(0, false, |b, i, j, _, _, _, _| {
        if let Some(i) = i
            && b.actors()[j].is_enemy()
            && let Some(cfg) = b.actors()[i].unit_config::<Demetr>()
        {
            let next = Cadence::new(cfg.interval, First::After(cfg.idle)).starting(b.time());
            if let Some(dash) = &mut dash_state(b, i).current {
                dash.next = next;
            }
        }
    });
    h.on_death_context.on(0, false, |b, j, reason, _, _| {
        if reason != DeathReason::Killed || !b.actors()[j].elite_or_boss() {
            return;
        }
        let now = b.time();
        for i in b.ally_indices().collect::<Vec<_>>() {
            if let Some(cfg) = b.actors()[i].unit_config::<Demetr>() {
                let listen = cfg.listen;
                if let Some(dash) = &mut dash_state(b, i).current
                    && dash
                        .last_hit
                        .is_some_and(|(target, at)| target == j && now - at <= listen + 1e-9)
                {
                    dash.last_hit = None;
                    dash.retarget = true;
                }
            }
        }
    });
    h.on_attack.on(-100, false, |b, attacker, _, _, _| {
        // The hit can make Demetr untargetable, so the attacker's block is checked again here.
        if let Some(i) = b.actors()[attacker].blocker()
            && b.actors()[i].flag(Flag::NoBlock)
            && b.actors()[i]
                .content()
                .get::<DashState>()
                .and_then(|state| state.current.as_ref())
                .is_some_and(|dash| dash.undead)
        {
            b.release_held(i);
        }
    });
    h.on_fatal.on(fatal_order::SKILL, false, |b, i, _, _, outcome| {
        if b.actors()[i].unit_config::<Demetr>().is_none() {
            return;
        }
        if skill_on(b, i, S3)
            && let Some(dash) = &mut dash_state(b, i).current
        {
            outcome.hold();
            if !std::mem::replace(&mut dash.undead, true) {
                let mut buff = Buff::new(UNDEAD, Value::Null);
                buff.flags = json!({"undeadable":true,"untargetable":true,"noBlock":true,"healFree":true});
                b.actor_mut(i).put(buff);
                b.after_effect(0., false, move |b| {
                    if dash_state(b, i).current.as_ref().is_some_and(|s| s.undead) {
                        b.end_skill(i);
                    }
                });
            }
        } else if b.actors()[i]
            .content()
            .get::<DashState>()
            .and_then(|s| s.grace_until)
            .is_some_and(|until| b.time() < until - 1e-9)
        {
            outcome.hold();
        }
    });
}
