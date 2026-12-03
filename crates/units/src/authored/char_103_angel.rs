use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

const S1: &str = "skchr_angel_1";
const S2: &str = "skchr_angel_2";
const S3: &str = "skchr_angel_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const BLESS_ALLY: &str = "talent:angel_bless_ally";
const GROUND: &str = "trait:angel_ground";

#[derive(Clone, Copy, Debug)]
struct Angel {
    atk: f64,
    hp: f64,
    ground_aspd: f64,
    ground_count: usize,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let (scale, hits) = if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        ("atk_scale", "times")
    } else {
        if skill.id == S3 {
            push_mod(&mut skill.mods, "batPct", n(bb, "base_attack_time", 0.));
        }
        ("attack@atk_scale", "attack@times")
    };
    skill.attack.enabled = true;
    skill.attack.attack_scale = Some(n(bb, scale, 1.));
    skill.attack.hits = Some(n(bb, hits, 1.).max(1.).floor() as usize);

    let talents = &d["namedTalents"];
    let trait_bb = &d["traitBb"];
    let cfg = Angel {
        atk: n(&talents[1]["bb"], "atk", 0.),
        hp: n(&talents[1]["bb"], "max_hp", 0.),
        ground_aspd: n(trait_bb, "attack_speed", 0.),
        ground_count: n(trait_bb, "cnt", 1.).max(1.).floor() as usize,
    };
    unit.talents.push(Talent::Permanent {
        key: "talent:angel_mag".into(),
        mods: vec![("aspd".into(), n(&talents[0]["bb"], "attack_speed", 0.))],
    });
    unit.talents.push(Talent::Permanent {
        key: "talent:angel_bless".into(),
        mods: vec![("atkPct".into(), cfg.atk), ("hpPct".into(), cfg.hp)],
    });
    unit.install_owned_hooks = Some(install_angel);
    unit.kit_config = Some(Rc::new(cfg));
    Ok(())
}

fn bless_ally(b: &mut Battle, i: usize, cfg: Angel) {
    if !b.actors()[i].alive {
        return;
    }
    let seat = b.actors()[i].field_seat();
    let candidates: Vec<_> = (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            j != i
                && a.is_operator()
                && a.alive
                && a.field_seat() == seat
                && !a.buffs().iter().any(|buff| buff.key == BLESS_ALLY)
        })
        .collect();
    if !candidates.is_empty() {
        let j = candidates[(b.rng_draw() * candidates.len() as f64) as usize];
        let mut buff = Buff::new(BLESS_ALLY, json!({"atkPct": cfg.atk, "hpPct": cfg.hp}));
        buff.source = Some(i);
        buff.persist = true;
        b.actor_mut(j).put(buff);
    }
}

fn ground_aspd(b: &mut Battle, i: usize, cfg: Angel) {
    let a = &b.actors()[i];
    let want =
        a.alive && !a.hidden && b.range_targets_in_index_order(i, true).len() >= cfg.ground_count;
    let present = a.buffs().iter().any(|buff| buff.key == GROUND);
    if want && !present {
        b.actor_mut(i)
            .put(Buff::new(GROUND, json!({"aspd": cfg.ground_aspd})));
    } else if !want && present {
        b.actor_mut(i).remove(GROUND);
    }
}

fn install_angel(b: &mut Battle, owner: usize) {
    b.hooks_mut()
        .on_deploy
        .on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let cfg = *b.actors()[i].unit_config::<Angel>().unwrap();
                // The initial board must finish deploying before the random ally is selected.
                b.after_effect(0., false, move |b| bless_ally(b, i, cfg));
            }
        });
    let cfg = *b.actors()[owner].unit_config::<Angel>().unwrap();
    if cfg.ground_aspd > 0. {
        // tier3.js groundAspd polls without an immediate first execution.
        b.every_owned_effect(owner, 0.1, false, move |b| {
            ground_aspd(b, owner, cfg);
            true
        });
    }
}
