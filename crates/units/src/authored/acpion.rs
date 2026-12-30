use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};

const S3: &str = "skchr_acpion_3";
pub(super) const SKILLS: &[&str] = &[S3];
const FRAGRANCE: &str = "acpion:fragrance";
const BOUNDLESS: &str = "acpion:boundless";
const SOL: &str = "acpion:sol";
// S3 timings in seconds: the first slash after the cast starts, and the gap between slashes.
const FIRST: f64 = 0.4;
const GAP: f64 = 1. / 6.;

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
    u.kit_config = Some(std::sync::Arc::new(Tulip {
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

/// S3 strikes one enemy at a time, the one with the highest hatred.
fn slash_target(b: &Battle, i: usize) -> Option<(usize, u32)> {
    let c = b.actors()[i].unit_config::<Tulip>()?;
    let targets = c.range.as_ref().map_or_else(
        || b.current_range_targets(i, true, false, None, 1),
        |range| b.grid_targets(i, range, false),
    );
    targets.first().map(|&j| (j, b.actors()[j].deployment()))
}

/// One slash on the kept target, wherever it is by now, or on a new one once it is dead. False: nobody is left and
/// the skill has ended.
fn slash(b: &mut Battle, i: usize, target: &mut Option<(usize, u32)>) -> bool {
    *target = target
        .filter(|&(j, seq)| b.actors()[j].alive && b.actors()[j].deployment() == seq)
        .or_else(|| slash_target(b, i));
    let Some((j, _)) = *target else {
        b.spell_found_no_target(i);
        return false;
    };
    let a = &b.actors()[i];
    let c = a.unit_config::<Tulip>().unwrap();
    let mut hit = DamageEvent::classified(
        Some(i), DamageType::Phys, a.s.atk * c.scale,
        DamagePath::Melee,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit.def_ignore_pct = c.penetration;
    hit.tags = vec!["skill", "slash"];
    b.deal_damage(j, hit);
    true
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
        // The opening deployment already counts as in battle, so the buff is refreshed on deploy.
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
        // The DP cost and the buff both come at the cast's start.
        let (cost, times) = (c.cost, c.times);
        dp(b, i, cost);
        let mut buff = Buff::new(FRAGRANCE, Value::Null);
        buff.left = FIRST + (times - 1) as f64 * GAP;
        buff.flags = json!({"invulnerable": true, "noBlock": true, "disarm": true});
        buff.source = Some(i);
        b.actor_mut(i).put(buff);
        b.release_held(i);
    });
    // The buff goes with the cast, however it finishes.
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).remove(FRAGRANCE);
        }
    });
    // The slashes start when the skill's spell lands. The cast has no target of its own: the first slash picks
    // one and the next ones keep it.
    h.on_skill_spell.on_owned(owner, 0, false, |b, i, skill| {
        if b.hook_owner() != Some(i) || skill.id != S3 {
            return;
        }
        let Some(times) = b.actors()[i].unit_config::<Tulip>().map(|c| c.times) else {
            return;
        };
        let deployment = b.actors()[i].deployment();
        let mut target = None;
        let mut left = times - 1;
        if !slash(b, i, &mut target) || left == 0 {
            return;
        }
        b.schedule_periodic(Cadence::delayed(GAP), Some(i), move |b| {
            let a = &b.actors()[i];
            if !a.alive || a.deployment() != deployment || a.cannot_use_abilities() {
                return false;
            }
            left -= 1;
            slash(b, i, &mut target) && left > 0
        });
    });
}
