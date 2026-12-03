use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, BuffTicker};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_gravel_1", "skchr_gravel_2"];
const SHADOW: &str = "gravel:shadow";
const RATS: &str = "gravel:rats";
const AURA: &str = "talent:gravel";

#[derive(Debug)]
struct Gravel {
    def: f64,
    shield: f64,
    aid: f64,
    cost_limit: Option<f64>,
    original_cost: f64,
}

#[derive(Debug, Default)]
struct SecondHit(bool);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let original_cost = unit.stats.cost;
    unit.stats.cost = (original_cost + n(t, "cost", 0.)).max(0.);
    unit.profile.hits = 2;
    let duration = n(bb, "duration", 10.);
    // 鼠群 keeps its timed shield also when it is not the season default (V3_1 defaults to S1; upstream
    // dev af85676c keys the same spec under skills[skchr_gravel_2]); the generic passive reading is gone.
    skill.timed_at_deployment(duration);
    unit.install_owned_hooks = Some(install_gravel);
    unit.kit_config = Some(Rc::new(Gravel {
        def: n(bb, "def", 0.),
        shield: n(bb, "hp_ratio", 0.),
        aid: n(t, "def", 0.),
        cost_limit: num(&t["cond.cost"]),
        original_cost,
    }));
    Ok(())
}

fn decay(b: &mut Battle, i: usize, ticked: &Buff) {
    let a = &b.actors()[i];
    let (Some(config), Some(skill), Some(mut ticker)) = (
        a.unit_config::<Gravel>(),
        a.unit_content().and_then(|unit| unit.skill.as_ref()),
        ticked.ticker,
    ) else {
        return;
    };
    let duration = skill.duration;
    let elapsed = ticker.data;
    let next = (duration - elapsed - 1.).max(0.);
    ticker.data += 1.;
    let mods = if ticked.key == SHADOW {
        json!({"defPct":config.def * next / duration})
    } else {
        let held = n(ticked.mods(), "shield", 0.);
        let remainder = if duration > elapsed {
            held * ((next / duration) / ((duration - elapsed) / duration))
        } else {
            held
        };
        json!({"shield":remainder})
    };
    replace_ticked_buff(b.actor_mut(i), ticked, mods, ticker);
}

fn replace_ticked_buff(actor: &mut Actor, ticked: &Buff, mods: Value, ticker: BuffTicker) {
    let mut updated = Buff::new(&ticked.key, mods);
    updated.seq = ticked.seq;
    updated.ticker = Some(ticker);
    updated.left = ticked.left;
    actor.put(updated);
}

fn install_gravel(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    // Rust represents the JS profile's hitDmgMul and second-hit SP rule with attack hooks.
    h.on_attack_begin.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().get_or_default::<SecondHit>().0 = false;
        }
    });
    h.on_damage_hit.on_owned(i, 0, false, |b, _, hit| {
        let i = b.hook_owner().unwrap();
        if hit.is_attack && hit.source == Some(i) {
            let a = b.actor_mut(i);
            hit.multiplier *= 0.5;
            let second = &mut a.content_mut().get_or_default::<SecondHit>().0;
            hit.no_sp |= *second;
            *second = true;
        }
    });
    let Some((aid, limit)) = b.actors()[i]
        .unit_config::<Gravel>()
        .filter(|c| c.aid != 0.)
        .and_then(|c| c.cost_limit.map(|limit| (c.aid, limit)))
    else {
        return;
    };
    b.every_owned_effect(i, 0.5, true, move |b| {
        if !b.actors()[i].alive || b.actors()[i].hidden {
            return true;
        }
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if !a.alive
                || a.is_enemy()
                || a.is_device()
                || j != i && a.is_isolated()
                || !a.unit_content().is_some_and(|d| {
                    a.unit_config::<Gravel>()
                        .map_or(d.stats.cost, |g| g.original_cost)
                        <= limit
                })
                || a.buffs().iter().any(|f| {
                    f.key == AURA
                        && f.source != Some(i)
                        && f.left > 0.05
                        && n(f.mods(), "defPct", 0.) > aid
                })
            {
                continue;
            }
            let mut buff = Buff::new(AURA, json!({"defPct":aid}));
            buff.left = 0.5 + 0.1;
            buff.source = Some(i);
            b.actor_mut(j).put(buff);
        }
        true
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, skill| {
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Gravel>() else {
            return;
        };
        let mut buff = if skill.id == SKILLS[0] && c.def > 0. {
            Buff::new(SHADOW, json!({"defPct":c.def}))
        } else if skill.id == SKILLS[1] && c.shield > 0. {
            Buff::new(RATS, json!({"shield": a.max_hp() * c.shield}))
        } else {
            return;
        };
        if skill.duration > 0. {
            buff.left = skill.duration;
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: 0.,
                tick: decay,
            });
            a.put(buff);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = b.actor_mut(i);
        if a.unit_config::<Gravel>().is_some() {
            a.remove(SHADOW);
            a.remove(RATS);
        }
    });
}
