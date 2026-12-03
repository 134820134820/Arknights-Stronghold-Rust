use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Attr, Battle, Buff, DamageEvent, Flag, PushDirection, hooks::Hooks,
};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};

const S1: &str = "skchr_ebnhlz_1";
const S2: &str = "skchr_ebnhlz_2";
const S3: &str = "skchr_ebnhlz_3";
const REMNANT: &str = "token_10024_ebnhlz_rcube";
const REMNANT_RADIUS: f64 = 1.35;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Config {
    skill: u8,
    normal: usize,
    elite: usize,
    energy: f64,
    skill_scale: f64,
    radius: f64,
    nearby_limit: usize,
    isolated: f64,
    splash: f64,
    elemental: f64,
    decay: f64,
    aspd: f64,
}
#[derive(Debug, Default)]
struct Energy {
    normal: usize,
    elite: usize,
    flights: HashMap<usize, VecDeque<(usize, f64)>>,
}
#[derive(Debug)]
struct Flash {
    summoned_at: f64,
    force: f64,
    scale: f64,
}
#[derive(Debug, Default)]
struct Armed(bool);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let t2 = &d["namedTalents"][1]["bb"];
    let h = &d["moduleTalents"];
    let (skill, skill_scale) = match sk.id.as_str() {
        S1 => {
            sk.attack.enabled = true;
            let scale = n(bb, "attack@atk_scale", 1.);
            sk.attack.attack_scale = Some(scale);
            sk.range = grid(&d["skill"]["rangeGrid"]);
            bat_layered(&d["skill"], &mut sk.mods, bat_mod(
                    n(bb, "base_attack_time", 0.),
                    unit.stats.bat,
                    yes(&d["skillText"], "intervalShorter"),
                ));
            (1, scale)
        }
        S2 => {
            sk.kind = SkillKind::Instant;
            sk.rule = SkillTrigger::Never;
            (2, 1.)
        }
        S3 => {
            push_mod(&mut sk.mods, "aspd", n(bb, "attack_speed", 0.));
            attack_bonus(sk, bb);
            unit.attack_condition = Some(|b, i, check| match check {
                AttackCheck::Target(j) if b.actors()[i].active => b.actors()[j].elite_or_boss(),
                _ => true,
            });
            (3, n(bb, "talent_scale_multiplier", 1.))
        }
        _ => unreachable!(),
    };
    unit.store_energy = Some(store);
    unit.install_owned_hooks = Some(install_tick);
    unit.kit_config = Some(Rc::new(Config {
        skill,
        normal: n(&d["traitBb"], "times", 3.).max(1.) as usize,
        elite: n(t, "times_2", 0.) as usize,
        energy: n(t, "atk_scale", 1.),
        skill_scale,
        radius: n(t2, "range_radius", 1.1),
        nearby_limit: n(t2, "cnt", 0.) as usize,
        isolated: n(t2, "atk_scale", 0.),
        splash: n(t2, "atk_scale_2", 0.),
        elemental: n(t2, "element_atk_scale", 0.),
        decay: n(h, "ep_damage_ratio", 0.),
        aspd: n(h, "attack_speed", 0.),
    }));
    Ok(())
}

fn energy(b: &mut Battle, i: usize) -> &mut Energy {
    b.actor_mut(i).content_mut().get_or_default::<Energy>()
}

fn flash_targets(b: &Battle, token: usize) -> impl Iterator<Item = usize> + '_ {
    b.centre_foes_in_radius(b.actors()[token].position(), REMNANT_RADIUS)
        .into_iter()
        .filter(|&j| {
            let target = &b.actors()[j];
            !target.is_flying() && !target.flag(Flag::Sleep)
        })
}

fn yiyin(b: &mut Battle, i: usize, j: usize, c: Config) {
    if !b.actors()[j].alive {
        return;
    }
    let others: Vec<_> = b
        .centre_foes_in_radius(b.actors()[j].position(), c.radius)
        .into_iter()
        .filter(|&e| e != j)
        .collect();
    let atk = b.actors()[i].s.atk;
    if others.len() <= c.nearby_limit {
        if c.isolated > 0. {
            b.damage_non_attack(i, j, DamageType::Arts, atk * c.isolated);
        }
    } else if c.splash > 0. {
        for e in others {
            b.damage_non_attack(i, e, DamageType::Arts, atk * c.splash);
        }
    }
    if c.elemental > 0.
        && b.actors()[j].alive
        && b.actors()[j]
            .buffs()
            .iter()
            .any(|x| x.key == "apoptosisBurst")
    {
        let mut event = DamageEvent::new(Some(i), DamageType::Elemental, atk * c.elemental);
        event.element = Some("apoptosis");
        b.deal_damage(j, event);
    }
}

fn summon(b: &mut Battle, i: usize) {
    let mut tiles: Vec<_> = b.free_summon_tiles(i).collect();
    let foes = b.ordered_ground_foes(i);
    b.shuffle_tiles(&mut tiles);
    let rank = |(r, c): (i32, i32)| {
        let mut nearest = f64::INFINITY;
        let mut rank = usize::MAX;
        for (k, &j) in foes.iter().enumerate() {
            let e = &b.actors()[j];
            if (e.y + 0.5).floor() as i32 == r && (e.x + 0.5).floor() as i32 == c {
                rank = rank.min(k);
            }
            nearest = nearest.min(simcore_engine::math::hypot(
                e.x - f64::from(c),
                e.y - f64::from(r),
            ));
        }
        (rank, nearest)
    };
    tiles.sort_by(|&a, &c| {
        let a = rank(a);
        let c = rank(c);
        a.0.cmp(&c.0).then(a.1.total_cmp(&c.1))
    });
    let v = energy(b, i);
    let count = tiles.len().min(v.normal + v.elite + 1);
    let spend = count.saturating_sub(1);
    let elite = spend.min(v.elite);
    v.elite -= elite;
    v.normal -= spend - elite;
    let summoned_at = b.time();
    for p in tiles.into_iter().take(count) {
        if let Some(j) = b.spawn_kit_token(i, REMNANT, p, |unit, d| {
            unit.profile.no_attack = true;
            unit.kit_config = Some(Rc::new(Flash {
                summoned_at,
                force: n(&d["skill"]["bb"], "force", 1.),
                scale: n(&d["skill"]["bb"], "atk_scale", 1.),
            }));
        }) {
            b.hooks_mut().on_tick.on_owned(j, 0, false, |b, now| {
                let Some(unit) = b.hook_owner() else { return };
                let a = &b.actors()[unit];
                if a.alive && a.unit_config::<Flash>().is_some_and(|c| c.summoned_at < now) {
                    flash(b, unit);
                }
            });
            let def = b.actors()[i].summon_definition(REMNANT).unwrap();
            let life = def["talents"]
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|t| num(&t["bb"]["duration"]))
                .unwrap_or(30.);
            if life > 0. {
                b.expire_token_after(j, life);
            }
        }
    }
}

fn flash(b: &mut Battle, i: usize) {
    if b.actors()[i].content().get::<Armed>().is_some_and(|f| f.0)
        || flash_targets(b, i).next().is_none()
    {
        return;
    }
    b.actor_mut(i).content_mut().insert(Armed(true));
    let seq = b.actors()[i].deployment();
    b.after_effect(0.93, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.deployment() != seq {
            return;
        }
        let cfg = a.unit_config::<Flash>().unwrap();
        let (scale, force) = (cfg.scale, cfg.force);
        let Some(owner) = a.summon_owner() else { return };
        let atk = b.actors()[owner].s.atk;
        for e in flash_targets(b, i).collect::<Vec<_>>() {
            let mut dmg = DamageEvent::new(Some(i), DamageType::Arts, atk * scale);
            dmg.is_skill = true;
            dmg.tags = vec!["summon", "ebnhlz:flashback"];
            b.deal_damage(e, dmg);
            if b.actors()[e].alive {
                b.push_enemy(i, e, force, PushDirection::Inward, false);
            }
        }
        b.withdraw_token(i);
    });
}

fn store(b: &mut Battle, i: usize) -> bool {
    let c = *b.actors()[i].unit_config::<Config>().unwrap();
    let elite_only = (c.skill == 3) && b.actors()[i].active;
    let v = b.actor_mut(i).content_mut().get_or_default::<Energy>();
    if elite_only {
        if v.normal + v.elite >= c.normal + c.elite {
            return false;
        }
        v.elite += 1;
    } else if v.normal < c.normal {
        v.normal += 1;
    } else if v.elite < c.elite {
        v.elite += 1;
    } else {
        return false;
    }
    true
}
pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if !b.actors()[i].is_move_deployment() && b.actors()[i].unit_config::<Config>().is_some() {
            *energy(b, i) = Energy::default();
        }
    });
    h.on_attack.on(0, false, |b, i, targets, _, _| {
        let a = &b.actors()[i];
        let Some(&c) = a.unit_config::<Config>() else {
            return;
        };
        let scale = c.energy * if a.active { c.skill_scale } else { 1. };
        for (k, &j) in targets.iter().enumerate() {
            if !b.actors()[j].is_enemy() {
                continue;
            }
            let elite = b.actors()[j].elite_or_boss();
            let v = energy(b, i);
            let n = if k == 0 {
                std::mem::take(&mut v.normal)
                    + if elite {
                        std::mem::take(&mut v.elite)
                    } else {
                        0
                    }
            } else {
                0
            };
            v.flights.entry(j).or_default().push_back((n, scale));
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, j, impact| {
        let Some(&c) = b.actors()[i]
            .unit_config::<Config>()
            .filter(|_| b.actors()[j].is_enemy())
        else {
            return;
        };
        let v = energy(b, i);
        let rec = v.flights.get_mut(&j).and_then(|q| q.pop_front());
        if v.flights.get(&j).is_some_and(|q| q.is_empty()) {
            v.flights.remove(&j);
        }
        yiyin(b, i, j, c);
        if let Some((n, scale)) = rec {
            for _ in 0..n {
                if !b.actors()[j].alive {
                    break;
                }
                let a = &b.actors()[i];
                let mut dmg = DamageEvent::new(
                    Some(i),
                    DamageType::Arts,
                    a.s.atk * scale * a.mul(Attr::AtkScaleMul),
                );
                dmg.is_attack = true;
                dmg.is_skill = impact.is_skill();
                dmg.tags.push("ebnhlz:energy");
                b.deal_damage(j, dmg);
                yiyin(b, i, j, c);
            }
        }
    });
    h.on_damaged
        .on(0, false, |b, source, j, kind, amount, _, _| {
            let Some(i) = source else { return };
            if kind != DamageType::Arts
                || amount <= 0.
                || !b.actors()[j].is_enemy()
                || b.actors()[j].hp() <= 0.
            {
                return;
            }
            let a = &b.actors()[i];
            let owner = if a.key() == REMNANT {
                a.summon_owner().unwrap_or(i)
            } else {
                i
            };
            if let Some(c) = b.actors()[owner]
                .unit_config::<Config>()
                .filter(|c| c.decay > 0.)
            {
                let mut dmg = DamageEvent::new(Some(i), DamageType::Element, amount * c.decay);
                dmg.element = Some("apoptosis");
                b.deal_damage(j, dmg);
            }
        });
    h.on_skill_open
        .on(0, false, |b, i, k| match k.id.as_str() {
            S2 => summon(b, i),
            S3 => {
                let v = energy(b, i);
                v.elite += std::mem::take(&mut v.normal);
            }
            _ => {}
        });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(&c) = b.actors()[i]
            .unit_config::<Config>()
            .filter(|c| c.skill == 3)
        {
            let v = energy(b, i);
            let keep = v.elite.min(c.elite);
            v.normal = c.normal.min(v.normal + v.elite - keep);
            v.elite = keep;
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Config>().is_some() {
            for j in 0..b.actors().len() {
                if b.actors()[j].key() == REMNANT && b.actors()[j].summon_owner() == Some(i) {
                    b.withdraw_token(j);
                }
            }
        }
        if b.actors()[i].is_enemy() {
            for j in 0..b.operator_count() {
                if let Some(v) = b.actor_mut(j).content_mut().get_mut::<Energy>() {
                    v.flights.remove(&i);
                }
            }
        }
    });
}

fn install_tick(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Config>().unwrap();
    let hooks = b.hooks_mut();
    if c.skill == 2 {
        hooks.on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            if b.skill_ready(i)
                && !a.active
                && a.can_act()
                && !a.flag(Flag::Silence)
                && b.free_summon_tiles(i).next().is_some()
            {
                b.activate_ready_skill(i, simcore_engine::engine::SkillActivation::StoredCharge);
            }
        });
    }
    if c.aspd != 0. {
        hooks.on_tick.on_owned(i, 0, false, |b, _| {
            refresh_stored(b, b.hook_owner().unwrap())
        });
        hooks
            .on_battle_start
            .on_owned(i, 0, false, |b| refresh_stored(b, b.hook_owner().unwrap()));
        hooks.on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                refresh_stored(b, i);
            }
        });
    }
}

fn refresh_stored(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let aspd = a.unit_config::<Config>().unwrap().aspd;
    let up = a.alive && !a.hidden;
    let v = energy(b, i);
    let want = up && v.normal + v.elite > 0;
    let a = b.actor_mut(i);
    let key = "trait:ebnhlz:stored";
    let has = a.buffs().iter().any(|x| x.key == key);
    if want && !has {
        a.put(Buff::new(key, json!({"aspd":aspd})));
    } else if !want && has {
        a.remove(key);
    }
}
