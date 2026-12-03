use super::char_250_phatom::no_operator_beside;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageCancellation, DamageEvent, Flag};
use std::{collections::BTreeMap, rc::Rc};

const S1: &str = "skchr_crosly_1";
const S2: &str = "skchr_crosly_2";
const S3: &str = "skchr_crosly_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const MISS_PRIORITY: i32 = 280;
const SMOKE: &[[i32; 2]] = &[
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
const WIDE_SMOKE: &[[i32; 2]] = &[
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

#[derive(Debug)]
struct Crosly {
    phys_cut: f64,
    arts_cut: f64,
    cut_scale: f64,
    fresh_damage: f64,
    fresh_stun: f64,
    lonely_attack: f64,
    s3_grid: Option<Range>,
    stun: f64,
    blast: f64,
    strike_interval: f64,
    mark_duration: f64,
}

impl Crosly {
    fn wide_smoke(&self) -> &[[i32; 2]] {
        self.s3_grid.as_deref().unwrap_or(WIDE_SMOKE)
    }
}

#[derive(Debug, Default)]
struct State {
    hurt_by: Vec<usize>,
    marks: BTreeMap<usize, f64>,
    next_strike: f64,
    skill_ends: f64,
}

#[derive(Debug)]
struct SmokeRoll {
    attack: u32,
    miss: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let duration = match s.id.as_str() {
        S2 => n(bb, "duration", 8.),
        _ => s.duration,
    };
    s.timed_at_deployment(duration);
    match s.id.as_str() {
        S1 => {
            attack_bonus(s, bb);
            let prob = n(bb, "prob", 0.);
            push_mod(&mut s.mods, "dodgePhys", prob);
            push_mod(&mut s.mods, "dodgeArts", prob);
        }
        S2 => {
            push_mod(&mut s.mods, "taunt", n(bb, "taunt_level", 0.));
            s.attack.no_attack = true;
        }
        _ => {
            push_mod(&mut s.mods, "blockCnt", -99.);
            s.attack.no_attack = true;
            s.attack.enabled = true;
            s.attack.attack_scale = Some(n(bb, "attack@atk_scale_s3", 1.));
            s.attack.hits = Some(n(bb, "attack@times", 2.).max(1.) as usize);
        }
    }
    unit.kit_config = Some(Rc::new(Crosly {
        phys_cut: n(t0, "damage_hitrate_physical", 0.).abs(),
        arts_cut: n(t0, "damage_hitrate_magical", 0.).abs(),
        cut_scale: n(bb, "talent_scale", 1.),
        fresh_damage: n(t1, "damage_scale", 1.),
        fresh_stun: n(&d["moduleTalents"], "one_minus_status_resistance", 0.),
        lonely_attack: n(&d["traitBb"], "atk", 0.),
        s3_grid: grid(&d["skill"]["rangeGrid"]),
        stun: n(bb, "attack@stun", 0.),
        blast: n(bb, "attack@atk_scale_s2", 0.),
        strike_interval: n(bb, "attack@s3_cd", 2.).max(0.1),
        mark_duration: n(bb, "mark_duration", 6.),
    }));
    Ok(())
}

fn smoke_hit(b: &mut Battle, _: usize, d: &mut DamageEvent) {
    let Some(enemy) = d.source.filter(|_| {
        d.is_attack && !d.cancel && matches!(d.kind, DamageType::Phys | DamageType::Arts)
    }) else {
        return;
    };
    let e = &b.actors()[enemy];
    if !e.is_enemy() || e.is_flying() {
        return;
    }
    let previous = d.source_attack.and_then(|attack| {
        e.content()
            .get::<SmokeRoll>()
            .filter(|roll| roll.attack == attack)
    });
    let miss = if let Some(roll) = previous {
        roll.miss
    } else {
        let mut cut = 0.;
        if !e.flag(Flag::Untargetable) && !e.flag(Flag::Sleep) && !e.stealthed() {
            for i in 0..b.actors().len() {
                let unit = &b.actors()[i];
                let Some(c) = unit
                    .unit_config::<Crosly>()
                    .filter(|_| unit.alive && !unit.hidden && unit.active)
                else {
                    continue;
                };
                let id = unit.skill_definition().map(|s| s.id.as_str());
                let mut chance = if d.kind == DamageType::Arts {
                    c.arts_cut
                } else {
                    c.phys_cut
                };
                if id == Some(S2) {
                    chance *= c.cut_scale;
                }
                let smoke = if id == Some(S3) {
                    c.wide_smoke()
                } else {
                    SMOKE
                };
                if chance > cut && b.inside_range(i, enemy, smoke) {
                    cut = chance;
                }
            }
        }
        let miss = cut > 0. && b.rng_draw() < cut.min(1.);
        if let Some(attack) = d.source_attack {
            b.actor_mut(enemy)
                .content_mut()
                .insert(SmokeRoll { attack, miss });
        }
        miss
    };
    if miss && d.cancel_for(DamageCancellation::Miss) {
        b.stop_propagation();
    }
}

fn lonely(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a
        .unit_config::<Crosly>()
        .filter(|c| c.lonely_attack > 0. && a.alive && !a.hidden)
    else {
        return;
    };
    let adjacent = !no_operator_beside(b, i);
    const KEY: &str = "trait:crosly:lonely";
    let held = a.buffs().iter().any(|buff| buff.key == KEY);
    if !adjacent && !held {
        let buff = Buff::new(KEY, json!({"atkPct": c.lonely_attack}));
        b.actor_mut(i).put(buff);
    } else if adjacent && held {
        b.actor_mut(i).remove(KEY);
    }
}

// `unit.canAct && !unit.s.flags.disarm`: both read her stats, syncing her HP.
fn can_strike(a: &simcore_engine::engine::Actor) -> bool {
    a.can_act() && !a.flag(Flag::Disarm)
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_hit.on(MISS_PRIORITY, false, smoke_hit);
    h.on_deploy.on(10, false, |b, i, _| {
        if b.actors()[i].unit_config::<Crosly>().is_some() && !b.actors()[i].is_move_deployment() {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .hurt_by
                .clear();
        }
    });
    h.on_deploy.on(0, false, |b, i, _| lonely(b, i));
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Crosly>().is_some() {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                if let Some(i) = b.hook_owner() {
                    lonely(b, i);
                }
            });
        }
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            lonely(b, i);
        }
    });
    h.on_damage_hit.on(0, false, |b, target, hit| {
        let Some(i) = hit.source.filter(|_| {
            hit.kind == DamageType::Phys
                && b.actors()[target].is_enemy()
                && !b.actors()[target].is_flying()
        }) else {
            return;
        };
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Crosly>()
            && !a
                .content()
                .get::<State>()
                .is_some_and(|s| s.hurt_by.contains(&target))
        {
            hit.multiplier *= c.fresh_damage;
        }
    });
    h.on_before_status
        .on(0, false, |b, source, target, status| {
            let Some(i) =
                source.filter(|_| status.status == Status::Stun && b.actors()[target].is_enemy())
            else {
                return;
            };
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Crosly>().filter(|c| c.fresh_stun > 0.)
                && !a
                    .content()
                    .get::<State>()
                    .is_some_and(|s| s.hurt_by.contains(&target))
            {
                status.duration *= (1. + c.fresh_stun).abs();
            }
        });
    h.on_damage_taken.on(0, false, |b, target, hit, _| {
        let Some(i) = hit.source.filter(|_| hit.kind != DamageType::Element) else {
            return;
        };
        if b.actors()[target].unit_config::<Crosly>().is_some()
            && b.actors()[i].is_enemy()
            && !hit
                .tags
                .iter()
                .any(|tag| matches!(*tag, "dot" | "periodic" | "hpLoss"))
        {
            let state = b.actor_mut(target).content_mut().get_or_default::<State>();
            if !state.hurt_by.contains(&i) {
                state.hurt_by.push(i);
            }
        }
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Crosly>()
            && a.active
            && a.skill_definition().is_some_and(|s| s.id == S3)
            && b.actors()[target].is_enemy()
        {
            let end = b.time() + c.mark_duration;
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .marks
                .insert(target, end);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if b.actors()[i].unit_config::<Crosly>().is_none() {
            return;
        }
        let now = b.time();
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.skill_ends = now + skill.duration.max(0.01);
        if skill.id == S3 {
            state.marks.clear();
            state.next_strike = now;
            let key = format!("skill:{}", i + 1);
            if let Some(mut buff) = b.actors()[i]
                .buffs()
                .iter()
                .find(|buff| buff.key == key)
                .cloned()
            {
                buff.flags = json!({"stealth": true});
                b.actor_mut(i).put(buff);
            }
        }
    });
    h.on_skill_tick.on_kit::<Crosly>(|b, i, skill| {
        let a = &b.actors()[i];
        let Some(c) = a
            .unit_config::<Crosly>()
            .filter(|_| skill.id == S3 && can_strike(a))
        else {
            return;
        };
        let Some(state) = a.content().get::<State>() else {
            return;
        };
        let now = b.time();
        if now + 1e-9 < state.next_strike {
            return;
        }
        let mut targets = b.grid_targets_unsorted(i, c.wide_smoke(), true);
        targets.retain(|j| state.marks.get(j).is_none_or(|&until| until <= now + 1e-9));
        b.sort_enemy_targets(i, &mut targets, None);
        let next = now + c.strike_interval;
        if let Some(&target) = targets.first()
            && b.force_attack(i, Some(&[target]), false)
        {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .next_strike = next;
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, target, hit| {
        let a = &b.actors()[i];
        if let Some(c) = a
            .unit_config::<Crosly>()
            .filter(|_| hit.is_skill() && a.skill_definition().is_some_and(|s| s.id == S3))
            && c.stun > 0.
            && b.actors()[target].alive
        {
            b.status(i, target, Status::Stun, c.stun);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Crosly>() else {
            return;
        };
        // reason === 'duration' first, then up / canAct / disarm (the stat reads sync her HP).
        if !a.skill_definition().is_some_and(|s| s.id == S2)
            || !a
                .content()
                .get::<State>()
                .is_some_and(|state| b.time() + DT + 1e-9 >= state.skill_ends)
            || !can_strike(a)
        {
            return;
        }
        let scale = c.blast;
        for target in b.grid_targets_unsorted(i, SMOKE, true) {
            if b.actors()[target].alive && scale > 0. {
                let a = &b.actors()[i];
                let amount = a.attack() * scale;
                let mut hit = DamageEvent::new(Some(i), DamageType::Phys, amount);
                hit.is_skill = true;
                hit.tags = vec!["skill", "crosly:blast"];
                b.deal_damage(target, hit);
            }
        }
    });
}
