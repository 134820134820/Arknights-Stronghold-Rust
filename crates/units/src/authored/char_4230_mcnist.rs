use super::*;
use simcore_engine::engine::Landing;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, RedeployCost, TileCoverage, stage::COLS,
};
use simcore_engine::unit_content::AttackCheck;
use simcore_model::{combat::Status, grid::Tile};

pub(super) const SKILLS: &[&str] = &["skchr_mcnist_1", "skchr_mcnist_2", "skchr_mcnist_3"];
const GRAF: &str = "token_10069_mcnist_mcgraf";
const TALENT_BARRIER: &str = "mcnist:t2:barrier";
const SKILL_BARRIER: &str = "mcnist:s2:barrier";
const CLUSTER: &str = "mcnist:cluster";
const BURST: &str = "mcnist:shieldBurst";
const X6: &[Tile] = &[
    (2, 0),
    (1, 0),
    (0, -2),
    (0, -1),
    (0, 0),
    (0, 1),
    (0, 2),
    (-1, 0),
    (-2, 0),
];
// Charge projectile: launch delay (s) and speed (tiles/s). Then the delay of the area hit, and the
// refresh interval and duration of the weaken aura.
const CHARGE_DELAY: f64 = 0.2;
const CHARGE_SPEED: f64 = 20.;
const X6_DELAY: f64 = 0.8;

#[derive(Debug, Clone, Copy)]
enum Mode {
    Cluster {
        times: usize,
        interval: f64,
        radius: f64,
        scale: f64,
    },
    Barrier {
        hp: f64,
        radius: f64,
        scale: f64,
        tremble: f64,
    },
    Cross {
        scale: f64,
        charge_scale: f64,
        charge_radius: f64,
    },
}

#[derive(Debug, Clone, Copy)]
struct Mechanist {
    mode: Mode,
    shield: f64,
}

#[derive(Debug, Clone, Copy)]
struct Graf {
    shield: f64,
    life: f64,
    aura_radius: f64,
    aura_start: f64,
    aura_step: f64,
    aura_period: f64,
}

#[derive(Debug, Default)]
struct GrafState {
    charging: bool,
    charge_landing: bool,
    weaken_from: Option<f64>,
}

#[derive(Debug, Default)]
struct BurstState {
    locked: bool,
    dodged: bool,
}

#[derive(Debug, Default)]
struct BlockedOnly(Vec<Tile>);

fn may_attack(b: &Battle, i: usize, check: AttackCheck) -> bool {
    let (AttackCheck::Target(j) | AttackCheck::LockedTarget(j)) = check else {
        return true;
    };
    let Some(extra) = b.actors()[i].content.get::<BlockedOnly>().filter(|e| !e.0.is_empty()) else {
        return true;
    };
    if b.actors()[j].blocker().is_some_and(|a| grafs(b, i).contains(&a)) {
        return true;
    }
    let keys: Vec<u16> =
        b.range_tiles_of(i).filter(|p| !extra.0.contains(p)).map(|(r, c)| (r * COLS + c) as u16).collect();
    b.body_in_keys(j, &keys)
}

struct HadBarrier;
struct HadSkillBarrier;

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let mode = match s.id.as_str() {
        "skchr_mcnist_1" => {
            s.kind = SkillKind::Ammo;
            s.ammo = n(bb, "attack@trigger_time", 3.).floor().max(1.) as usize;
            bat_layered(
                &d["skill"],
                &mut s.mods,
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            let scale = n(bb, "attack@atk_scale", 1.);
            let radius = n(bb, "attack@projectile_range", 1.1);
            s.attack.enabled = true;
            s.attack.attack_scale = Some(scale);
            s.attack.splash_radius = Some(radius);
            Mode::Cluster {
                times: n(bb, "attack@times", 5.).floor().max(1.) as usize,
                interval: n(bb, "attack@interval", 0.2),
                radius,
                scale,
            }
        }
        "skchr_mcnist_2" => {
            s.kind = SkillKind::Ammo;
            s.ammo = n(bb, "trigger_time", 6.).floor().max(1.) as usize;
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            Mode::Barrier {
                hp: n(bb, "hp_ratio", 0.),
                radius: n(bb, "range_radius", 1.5),
                scale: n(bb, "atk_scale", 2.),
                tremble: n(bb, "not_combat", 2.),
            }
        }
        "skchr_mcnist_3" => {
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            bat_layered(
                &d["skill"],
                &mut s.mods,
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            s.ally_targets = Some(false);
            s.attack.enabled = true;
            s.attack.damage = Some(DamageType::Arts);
            s.attack.hits = Some(0);
            u.attack_condition = Some(may_attack);
            Mode::Cross {
                scale: n(bb, "attack@atk_scale", 1.),
                charge_scale: n(bb, "atk_scale", 3.),
                charge_radius: n(bb, "projectile_range", 1.5),
            }
        }
        _ => return Err("invalid Mechanist skill".into()),
    };
    let t2 = &d["namedTalents"][1]["bb"];
    u.on_landing = Some(land);
    u.kit_config = Some(std::sync::Arc::new(Mechanist {
        mode,
        shield: n(t2, "hp_ratio", 0.),
    }));
    u.board_token = Some(graf_kit);
    Ok(())
}

fn graf_kit(owner: &UnitContent, token: &mut UnitContent, def: &Value) -> Result<bool, String> {
    if token.id != GRAF {
        return Ok(false);
    }
    let cfg = owner
        .kit_config
        .as_ref()
        .and_then(|c| c.downcast_ref::<Mechanist>())
        .ok_or("Structure Principle has no Mechanist kit")?;
    let talent = |key: &str| {
        def["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| &t["bb"])
            .find(|bb| bb[key].is_number())
            .unwrap_or(&Value::Null)
    };
    let aura = talent("atk_interval");
    let life = n(talent("skill@duration"), "skill@duration", 30.);
    token.kit_config = Some(std::sync::Arc::new(Graf {
        shield: n(talent("hp_ratio"), "hp_ratio", cfg.shield),
        // The negative module override is gated to Integrated Strategies.
        life: if life > 0. { life } else { 30. },
        aura_radius: n(aura, "range_radius", 1.5),
        aura_start: n(aura, "atk", -0.5).abs(),
        aura_step: n(aura, "atk_interval", 0.025).abs(),
        aura_period: n(aura, "interval", 1.).abs().max(1e-9),
    }));
    token
        .initial_token_flags
        .before
        .push(("mcnist:graf:abnormal", json!({"noHeal":true})));
    token.skill = None;
    Ok(true)
}

fn cfg(b: &Battle, i: usize) -> Option<Mechanist> {
    b.actors()[i].unit_config::<Mechanist>().copied()
}

fn holder_owner(b: &Battle, i: usize) -> Option<usize> {
    if cfg(b, i).is_some() {
        Some(i)
    } else {
        b.actors()[i].unit_config::<Graf>()?;
        summon_owner_config::<Mechanist>(b, i).map(|(owner, _)| owner)
    }
}

fn grafs(b: &Battle, owner: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.summon_owner() == Some(owner) && a.key() == GRAF)
        .map(|(i, _)| i)
        .collect()
}

fn barrier(b: &mut Battle, owner: usize, holder: usize, key: &'static str, ratio: f64) {
    if ratio <= 0. || !b.actors()[holder].alive {
        return;
    }
    b.actor_mut(holder).remove(key);
    let mut buff = Buff::new(key, Value::Null);
    buff.source = Some(owner);
    buff.set_absorption(b.actors()[holder].max_hp() * ratio);
    buff.injury.shield_types = Some(&[DamageType::Phys, DamageType::Arts]);
    b.actor_mut(holder).put(buff);
}

fn barrier_left(b: &Battle, holder: usize, owner: usize, key: &'static str) -> bool {
    b.actors()[holder]
        .buffs
        .iter()
        .any(|v| v.key == key && v.source == Some(owner) && v.absorption() > 1e-9)
}

fn damage(owner: usize, kind: DamageType, amount: f64, key: &'static str) -> DamageEvent {
    let mut hit = DamageEvent::classified(Some(owner), kind, amount, DamagePath::NotApplicable, AttackType::Normal);
    hit.is_skill = true;
    hit.tags = vec!["skill", key];
    hit
}

fn schedule_return(b: &mut Battle, token: usize) {
    let Some(u) = b.actors()[token].unit_content() else {
        return;
    };
    b.respawn_hand_token_after(token, u.stats.respawn_time);
}

// The collision stop and the actual landing tile are kept separate.
fn charge_tiles(b: &Battle, token: usize) -> (Tile, Tile) {
    let home = b.actors()[token].tile();
    let front = b.actors()[token].front_tile();
    let (dr, dc) = (front.0 - home.0, front.1 - home.1);
    let mut stop = home;
    let mut land = home;
    for k in 1..32 {
        let p = (home.0 + dr * k, home.1 + dc * k);
        let grid = b.battlefield();
        if !grid.ground_passable(p)
            || !grid.terrain_low(p)
            || b.actors().iter().any(|a| {
                let (x, y) = a.position();
                a.is_enemy()
                    && a.alive
                    && !a.hidden
                    && ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32) == p
            })
        {
            break;
        }
        stop = p;
        if grid.can_stand(p) && !b.reserved(p, None) {
            land = p;
        }
    }
    (stop, land)
}

fn charge(b: &mut Battle, owner: usize, token: usize, mode: Mode) {
    let Mode::Cross {
        charge_scale,
        charge_radius,
        ..
    } = mode
    else {
        return;
    };
    if !b.actors()[token].alive || b.actors()[token].hidden {
        return;
    }
    let (stop, land) = charge_tiles(b, token);
    let home = b.actors()[token].tile();
    let distance = (stop.0 - home.0).abs() + (stop.1 - home.1).abs();
    b.actor_mut(token)
        .content_mut()
        .get_or_default::<GrafState>()
        .charging = true;
    b.withdraw_token(token);
    b.actor_mut(token)
        .content_mut()
        .get_or_default::<GrafState>()
        .charging = false;
    let atk = b.actors()[owner].s.atk;
    b.after_effect(
        CHARGE_DELAY + f64::from(distance) / CHARGE_SPEED,
        false,
        move |b| {
            let point = (f64::from(stop.1), f64::from(stop.0));
            for enemy in b.foes_in_collider_radius(point, charge_radius) {
                b.deal_damage(
                    enemy,
                    damage(owner, DamageType::Phys, atk * charge_scale, "mcnist:charge"),
                );
            }
            if b.actors()[token].alive {
                return;
            }
            if b.actors()[owner].alive && !b.actors()[owner].hidden {
                b.actor_mut(token)
                    .content_mut()
                    .get_or_default::<GrafState>()
                    .charge_landing = true;
                if b.redeploy_token_at(token, land) || b.redeploy_home(token, RedeployCost::Free) {
                    return;
                }
                b.actor_mut(token)
                    .content_mut()
                    .get_or_default::<GrafState>()
                    .charge_landing = false;
            }
            schedule_return(b, token);
        },
    );
}

fn hold_weaken(b: &mut Battle, token: usize, owner: usize, c: Graf) {
    let a = &b.actors()[token];
    let since = a
        .content()
        .get::<GrafState>()
        .and_then(|s| s.weaken_from)
        .filter(|_| a.alive && !a.hidden && b.actors()[owner].active);
    let value = since.map_or(0., |since| {
        let steps = ((b.time() - since) / c.aura_period + 1e-9).floor();
        (c.aura_start - c.aura_step * steps).max(0.)
    });
    let (x, y) = a.position();
    // The aura marks by overlap with an unscaled 1.0 circle. The effect refreshes by centre distance and
    // requires this token's own mark on the target.
    let mut foes =
        if value > 0. { b.centre_foes_in_radius((x, y), c.aura_radius) } else { Vec::new() };
    foes.retain(|&enemy| b.actors()[enemy].overlaps_circle(x, y, 1.));
    b.lease_status_on(&foes, Status::Weaken, token, value);
}

fn on_graf_deploy(b: &mut Battle, token: usize, owner: usize, c: Graf, mode: Mode) {
    barrier(b, owner, token, TALENT_BARRIER, c.shield);
    b.expire_token_after(token, c.life);
    b.actor_mut(token).content_mut().get_or_default::<GrafState>().weaken_from = None;
    if b.actors()[owner].active
        && let Mode::Barrier { hp, .. } = mode
    {
        barrier(b, owner, token, SKILL_BARRIER, hp);
    }
}

/// 结构性原理 answers the end of its entrance with its weakening and, unless it has just charged, its charge.
fn on_graf_located(b: &mut Battle, token: usize, owner: usize, mode: Mode) {
    let now = b.time();
    let active = b.actors()[owner].active;
    let state = b
        .actor_mut(token)
        .content_mut()
        .get_or_default::<GrafState>();
    let charge_landing = std::mem::take(&mut state.charge_landing);
    state.weaken_from = (active && matches!(mode, Mode::Cross { .. })).then_some(now);
    if active && matches!(mode, Mode::Cross { .. }) && !charge_landing {
        charge(b, owner, token, mode);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, token| {
        if let Some(c) = b.actors()[token].unit_config::<Graf>().copied()
            && let Some(owner) = b.actors()[token].summon_owner()
        {
            b.hold_aura(token, move |b| hold_weaken(b, token, owner, c));
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = cfg(b, i) {
            for token in grafs(b, i) {
                if !b.actors()[token].alive {
                    b.ready_hand_token(token);
                }
            }
            barrier(b, i, i, TALENT_BARRIER, c.shield);
        } else if let Some(c) = b.actors()[i].unit_config::<Graf>().copied()
            && let Some((owner, host)) = summon_owner_config::<Mechanist>(b, i)
        {
            on_graf_deploy(b, i, owner, c, host.mode);
        }
    });
    h.on_located.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Graf>().is_some()
            && let Some((owner, host)) = summon_owner_config::<Mechanist>(b, i)
        {
            on_graf_located(b, i, owner, host.mode);
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if cfg(b, i).is_some() {
            for token in grafs(b, i) {
                b.knock_out(token);
            }
        } else if b.actors()[i].unit_config::<Graf>().is_some() {
            if b.actors()[i]
                .content()
                .get::<GrafState>()
                .is_some_and(|s| s.charging)
            {
                b.keep_token_tile(i);
            } else {
                schedule_return(b, i);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, owner, _| {
        match cfg(b, owner).map(|c| c.mode) {
            Some(Mode::Barrier { hp, .. }) => {
                barrier(b, owner, owner, SKILL_BARRIER, hp);
                for token in grafs(b, owner) {
                    barrier(b, owner, token, SKILL_BARRIER, hp);
                }
            }
            Some(mode @ Mode::Cross { .. }) => {
                if let Some(token) = grafs(b, owner)
                    .into_iter()
                    .find(|&i| b.actors()[i].alive && !b.actors()[i].hidden)
                {
                    charge(b, owner, token, mode);
                }
            }
            _ => {}
        }
    });
    h.on_skill_ammo_cost.on(0, false, |b, owner, cost| {
        if cfg(b, owner).is_some_and(|c| matches!(c.mode, Mode::Barrier { .. })) {
            *cost = 0;
        }
    });
    h.on_attack.on(0, false, |b, owner, targets, is_skill, _| {
        let Some(Mode::Cross { scale, .. }) = cfg(b, owner).map(|c| c.mode) else {
            return;
        };
        if !is_skill {
            return;
        }
        let Some(&target) = targets.iter().find(|&&i| b.actors()[i].is_enemy()) else {
            return;
        };
        let (x, y) = b.actors()[target].position();
        let (r, c) = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        let atk = b.actors()[owner].s.atk;
        b.after_effect(X6_DELAY, false, move |b| {
            let tiles: Vec<_> = X6.iter().map(|&(dr, dc)| (r + dr, c + dc)).collect();
            for enemy in b.enemies_on_tiles(&tiles, TileCoverage::Collider, true) {
                let event = b.unit_attack(owner).bind(damage(owner, DamageType::Arts, atk * scale, "mcnist:cross"));
                b.deal_damage(enemy, event);
            }
        });
    });
    on_kit_tick::<Mechanist>(h, |b, _, slots| {
        for &owner in slots {
            if b.actors()[owner].active
                && cfg(b, owner).is_some_and(|c| matches!(c.mode, Mode::Cross { .. }))
            {
                let mut tiles: Vec<Tile> = grafs(b, owner)
                    .into_iter()
                    .filter(|&i| b.actors()[i].alive && !b.actors()[i].hidden)
                    .flat_map(|i| b.actors()[i].blocked_enemies().iter().copied())
                    .filter(|&j| b.actors()[j].alive)
                    .map(|j| {
                        let (x, y) = b.actors()[j].position();
                        ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32)
                    })
                    .collect();
                let mut blocked = tiles.clone();
                if !blocked.is_empty() {
                    let own: Vec<_> = b.tiles_in_grid(owner, &b.unit_range(owner)).collect();
                    blocked.retain(|p| !own.contains(p));
                }
                b.actor_mut(owner).content_mut().insert(BlockedOnly(blocked));
                tiles.sort_unstable();
                tiles.dedup();
                b.set_extra_range(owner, tiles);
            }
        }
    });
    h.on_skill_end.on(0, false, |b, owner, _| {
        if cfg(b, owner).is_some_and(|c| matches!(c.mode, Mode::Cross { .. })) {
            b.set_extra_range(owner, Vec::new());
            b.actor_mut(owner).content_mut().insert(BlockedOnly::default());
        }
    });
    h.on_damage_hit.on(-1000, false, |b, holder, event| {
        if event.cancel || !matches!(event.kind, DamageType::Arts | DamageType::Phys) {
            return;
        }
        let Some(owner) = holder_owner(b, holder) else {
            return;
        };
        if barrier_left(b, holder, owner, TALENT_BARRIER) {
            event.mark::<HadBarrier>(owner);
        }
        if barrier_left(b, holder, owner, SKILL_BARRIER) {
            event.mark::<HadBarrier>(owner);
            event.mark::<HadSkillBarrier>(owner);
        }
    });
    h.on_damage_hit.on(1000, false, |b, holder, event| {
        if b.actors()[holder]
            .content()
            .get::<BurstState>()
            .is_some_and(|s| s.locked)
        {
            event.cancel = true;
        }
    });
    h.on_hp_damage.on(0, false, |b, holder, event, hp| {
        if let Some(owner) = holder_owner(b, holder)
            && event.marked_by::<HadBarrier>(owner)
            && !barrier_left(b, holder, owner, TALENT_BARRIER)
            && !barrier_left(b, holder, owner, SKILL_BARRIER)
        {
            hp.amount = 0.;
        }
    });
    h.on_dodge.on(0, false, |b, target, event| {
        if event.tags.contains(&BURST) {
            b.actor_mut(target)
                .content_mut()
                .get_or_default::<BurstState>()
                .dodged = true;
        }
    });
    h.on_damage_taken.on(-50, false, |b, holder, event, _| {
        let Some(owner) = holder_owner(b, holder) else {
            return;
        };
        let Some(Mode::Barrier {
            hp,
            radius,
            scale,
            tremble,
        }) = cfg(b, owner).map(|c| c.mode)
        else {
            return;
        };
        if !event.marked_by::<HadSkillBarrier>(owner)
            || barrier_left(b, holder, owner, SKILL_BARRIER)
            || !b.actors()[owner].active
            || !b.actors()[holder].alive
        {
            return;
        }
        b.actor_mut(holder)
            .content_mut()
            .get_or_default::<BurstState>()
            .locked = true;
        for enemy in b.centre_foes_in_radius(b.actors()[holder].position(), radius) {
            b.actor_mut(enemy)
                .content_mut()
                .get_or_default::<BurstState>()
                .dodged = false;
            let atk = b.actors()[owner].s.atk;
            b.deal_damage(enemy, damage(owner, DamageType::Arts, atk * scale, BURST));
            if b.actors()[enemy].alive
                && !b.actors()[enemy]
                    .content()
                    .get::<BurstState>()
                    .is_some_and(|s| s.dodged)
            {
                b.status(owner, enemy, Status::Tremble, tremble);
            }
        }
        b.actor_mut(holder)
            .content_mut()
            .get_or_default::<BurstState>()
            .locked = false;
        let Some(unit) = b.actors()[owner].unit_content().cloned() else {
            return;
        };
        if b.actors()[owner].active
            && b.actors()[owner].skill_rounds() > 0
            && b.actors()[holder].alive
        {
            if b.spend_skill_ammo(owner, 1, unit.skill.as_ref()) {
                b.end_skill(owner);
            }
            barrier(b, owner, holder, SKILL_BARRIER, hp);
        }
    });
}

fn land(b: &mut Battle, shot: Landing) {
    let Some(Mode::Cluster { times, interval, radius, scale }) =
        shot.config::<Mechanist>(b).filter(|_| shot.is_skill()).map(|c| c.mode)
    else { return };
    for k in 1..times {
        b.after_effect(interval * k as f64, false, move |b| {
            for enemy in b.foes_in_collider_radius(shot.point, radius) {
                let mut event = shot.strike(b, DamageType::Phys, scale, DamagePath::NotApplicable, AttackType::Normal);
                event.tags = vec!["skill", CLUSTER];
                event.off_target = true;
                b.deal_damage(enemy, event);
            }
        });
    }
}
