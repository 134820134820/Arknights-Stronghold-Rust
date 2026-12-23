use super::*;
use simcore_engine::engine::{Battle, SpGainOptions, SpSource};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_bpipe_2", "skchr_bpipe_3"];

#[derive(Clone, Copy, Debug)]
struct Bagpipe {
    chance: f64,
    talent_scale: f64,
    initial_sp: f64,
    low_hp: f64,
    low_hp_scale: f64,
}

#[derive(Debug, Default)]
struct Loading(bool);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match s.id.as_str() {
        "skchr_bpipe_2" => {
            s.kind = instant_kind(s.charges);
            s.attack.enabled = true;
            s.attack.attack_scale = Some(n(bb, "atk_scale", 1.45));
            s.attack.hits = Some(2);
        }
        "skchr_bpipe_3" => {
            attack_bonus(s, bb);
            push_mod(&mut s.mods, "defPct", n(bb, "def", 0.));
            push_mod(&mut s.mods, "blockCnt", n(bb, "block_cnt", 1.));
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            s.attack.hits = Some(3);
        }
        _ => {
            attack_bonus(s, bb);
            push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
        }
    }
    let talents = &d["talents"];
    let trait_bb = &d["traitBb"];
    u.kit_config = Some(Rc::new(Bagpipe {
        chance: n(&talents[0]["bb"], "prob", 0.25),
        talent_scale: n(&talents[0]["bb"], "atk_scale", 1.3),
        initial_sp: n(&talents[1]["bb"], "sp", 6.),
        low_hp: n(trait_bb, "hp_ratio", 0.),
        low_hp_scale: n(trait_bb, "atk_scale", 0.),
    }));
    u.install_owned_hooks = Some(install_bagpipe);
    Ok(())
}

fn install_bagpipe(b: &mut Battle, owner: usize) {
    let cfg = *b.actors()[owner].unit_config::<Bagpipe>().unwrap();
    let h = b.hooks_mut();
    h.on_before_attack
        .on_owned(owner, 0, false, |b, i, targets, _, profile| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Bagpipe>().copied() else {
                return;
            };
            let boost = b.rng_draw() < c.chance;
            b.actor_mut(i).content_mut().get_or_default::<Loading>().0 = boost;
            if boost {
                let mut extra = b.unsorted_range_targets(i);
                extra.retain(|j| !targets.contains(j));
                b.sort_enemy_targets(i, &mut extra, profile.priority);
                targets.extend(extra.first().copied());
            }
        });
    h.on_damage_hit.on_owned(owner, 0, false, |b, _, hit| {
        let i = b.hook_owner().unwrap();
        if hit.source == Some(i)
            && hit.is_attack
            && b.actors()[i].content.get::<Loading>().is_some_and(|v| v.0)
        {
            // A successful talent roll scales the attack before defence.
            hit.amount *= b.actors()[i].unit_config::<Bagpipe>().unwrap().talent_scale;
        }
    });
    h.on_attack.on_owned(owner, 0, false, |b, i, _, _, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().get_or_default::<Loading>().0 = false;
        }
    });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        let source = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        if a.field_seat() == b.actors()[source].field_seat()
            && a.is_operator()
            && a.profession() == Some("PIONEER")
            && a.skill_definition().is_some()
        {
            let sp = b.actors()[source]
                .unit_config::<Bagpipe>()
                .unwrap()
                .initial_sp;
            b.gain_skill_points(i, sp, SpSource::Init, SpGainOptions::default());
        }
    });
    if cfg.low_hp > 0. && cfg.low_hp_scale > 0. {
        h.on_damage_hit.on_owned(owner, 0, false, |b, target, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source != Some(i) || !hit.is_attack {
                return;
            }
            let c = b.actors()[i].unit_config::<Bagpipe>().unwrap();
            let enemy = &b.actors()[target];
            if enemy.is_enemy() && enemy.hp_ratio() <= c.low_hp {
                hit.amount *= c.low_hp_scale;
            }
        });
    }
}
