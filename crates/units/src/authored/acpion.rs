use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use std::rc::Rc;

const S3: &str = "skchr_acpion_3";
pub(super) const SKILLS: &[&str] = &[S3];
const FRAGRANCE: &str = "acpion:fragrance";
const BOUNDLESS: &str = "acpion:boundless";
const SOL: &str = "acpion:sol";
const FIRST: f64 = 0.4;
const GAP: f64 = 1. / 6.;
const END: f64 = 0.233;

#[derive(Debug)]
struct Tulip {
    cost: f64,
    scale: f64,
    penetration: f64,
    times: usize,
    range: Option<Vec<[i32; 2]>>,
    sp: f64,
    casts: usize,
    kill_dp: f64,
    block_atk: f64,
    block_def: f64,
}

#[derive(Default, Debug)]
struct Casts(usize);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let atk = n(t1, "atk", 0.);
    if atk != 0. {
        u.talents.push(Talent::Permanent {
            key: "acpion:tide".into(),
            mods: vec![("atkPct".into(), atk)],
        });
    }
    skill.kind = SkillKind::Instant;
    u.kit_config = Some(Rc::new(Tulip {
        cost: n(bb, "cost", 0.),
        scale: n(bb, "atk_scale", 1.),
        penetration: n(bb, "def_penetrate", 0.),
        times: n(bb, "times", 8.).floor().max(1.) as usize,
        range: grid(&d["skill"]["rangeGrid"]).filter(|range| !range.is_empty()),
        sp: n(t0, "sp_recovery_per_sec", 0.),
        casts: n(t0, "cnt", 2.).floor().max(1.) as usize,
        kill_dp: n(t1, "cost", 0.),
        block_atk: n(tb, "atk", 0.),
        block_def: n(tb, "def", 0.),
    }));
    u.install_owned_hooks = Some(install_tulip);
    Ok(())
}

fn dp(b: &mut Battle, i: usize, amount: f64) {
    if amount > 0. {
        b.add_dp(i, amount);
    }
}

fn refresh_sol(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Tulip>() else {
        return;
    };
    let (atk, def) = (c.block_atk, c.block_def);
    let want = (atk != 0. || def != 0.) && a.alive && !a.hidden && a.is_blocking();
    let have = a.buffs().iter().any(|f| f.key == SOL);
    if want && !have {
        b.actor_mut(i)
            .put(Buff::new(SOL, json!({"atkPct": atk, "defPct": def})));
    } else if !want && have {
        b.actor_mut(i).remove(SOL);
    }
}

fn slash(b: &mut Battle, i: usize, deployment: u32) {
    let a = &b.actors()[i];
    if !a.alive || a.hidden || a.deployment() != deployment {
        return;
    }
    let Some(c) = a.unit_config::<Tulip>() else {
        return;
    };
    let targets = c.range.as_ref().map_or_else(
        || b.range_targets_in_index_order(i, false),
        |range| b.grid_targets_unsorted(i, range, false),
    );
    let (scale, penetration) = (c.scale, c.penetration);
    for j in targets {
        let mut hit = DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].s.atk * scale);
        hit.is_skill = true;
        hit.def_ignore_pct = penetration;
        hit.tags = vec!["skill", "slash"];
        b.deal_damage(j, hit);
    }
}

fn install_tulip(b: &mut Battle, owner: usize) {
    let c = b.actors()[owner].unit_config::<Tulip>().unwrap();
    let has_sp = c.sp > 0.;
    let has_kill_dp = c.kill_dp > 0.;
    let has_module = c.block_atk != 0. || c.block_def != 0.;
    let h = b.hooks_mut();
    if has_sp {
        h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = b.actor_mut(i);
            if let Some(c) = a.unit_config::<Tulip>().filter(|c| c.sp > 0.) {
                let sp = c.sp;
                a.content_mut().get_or_default::<Casts>().0 = 0;
                a.put(Buff::new(BOUNDLESS, json!({"spRecoveryFlat": sp})));
            }
        });
        h.on_skill_start.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = b.actor_mut(i);
            if let Some(c) = a.unit_config::<Tulip>().filter(|c| c.sp > 0.) {
                let limit = c.casts;
                let casts = a.content_mut().get_or_default::<Casts>();
                casts.0 += 1;
                if casts.0 >= limit {
                    a.remove(BOUNDLESS);
                }
            }
        });
    }
    if has_kill_dp {
        h.on_kill_victim
            .on_owned(owner, 0, false, |b, killer, victim| {
                let i = b.hook_owner().unwrap();
                if killer == Some(i)
                    && b.actors()[victim].is_enemy()
                    && let Some(c) = b.actors()[i].unit_config::<Tulip>()
                {
                    dp(b, i, c.kill_dp);
                }
            });
    }
    if has_module {
        h.on_tick.on_owned(owner, 0, false, |b, _| {
            if let Some(i) = b.hook_owner() {
                refresh_sol(b, i);
            }
        });
        h.on_battle_start.on_owned(owner, 0, false, |b| {
            if let Some(i) = b.hook_owner() {
                refresh_sol(b, i);
            }
        });
        // tier1.js toggleBuff: battle.started is already true at the opening deployment.
        h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                refresh_sol(b, i);
            }
        });
    }
    h.on_before_status
        .on_owned(owner, 0, false, |b, _, i, event| {
            if b.hook_owner() == Some(i)
                && matches!(event.status, Status::Stun | Status::Freeze)
                && b.actors()[i].buffs().iter().any(|f| f.key == FRAGRANCE)
            {
                event.cancel = true;
            }
        });
    h.on_skill_open.on_owned(owner, 0, false, |b, i, skill| {
        if b.hook_owner() != Some(i) || skill.id != S3 {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Tulip>() else {
            return;
        };
        let (cost, times, deployment) = (c.cost, c.times, a.deployment());
        dp(b, i, cost);
        let mut buff = Buff::new(FRAGRANCE, Value::Null);
        buff.left = FIRST + (times - 1) as f64 * GAP + END;
        buff.flags = json!({"invulnerable": true, "noBlock": true, "disarm": true});
        buff.source = Some(i);
        b.actor_mut(i).put(buff);
        b.release_held(i);
        for hit in 0..times {
            b.after_effect(FIRST + hit as f64 * GAP, false, move |b| {
                slash(b, i, deployment);
            });
        }
    });
}
