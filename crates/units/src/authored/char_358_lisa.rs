use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, BuffTicker};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_lisa_1", "skchr_lisa_2", "skchr_lisa_3"];

// Seconds between aura refreshes, and the lifetime of each refreshed buff.
const AURA_IV: f64 = 0.25;
const AURA_DUR: f64 = 0.5;
const SP_AURA: &str = "aura:spRecovery";

#[derive(Clone, Debug)]
struct Lisa {
    support_sp: f64,
    fragile: f64,
    boost: f64,
    heal_ratio: f64,
    module_sp: f64,
    /// S3 狐火渺然 is the selected skill: its grid selects the allies that regenerate.
    fox: Option<Range>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let val = |key, default| n(bb, key, default);
    let mut fox = None;
    match skill.id.as_str() {
        "skchr_lisa_1" => {
            // mods() drops zero entries
            for (key, name) in [("atk", "atkPct"), ("attack_speed", "aspd")] {
                if val(key, 0.0) != 0.0 {
                    push_mod(&mut skill.mods, name, val(key, 0.0));
                }
            }
        }
        "skchr_lisa_2" => {
            skill.kind = SkillKind::Toggle;
            if val("atk", 0.0) != 0.0 {
                attack_bonus(skill, bb);
            }
            skill.max_targets = Some(val("attack@max_target", 2.0).max(1.0) as usize);
        }
        _ => {
            skill.range = grid(&raw["rangeGrid"]);
            skill.attack.no_attack = true;
            skill.attack.enabled = true;
            fox = Some(skill.range.clone().unwrap_or_default());
        }
    }
    let t1 = &d["namedTalents"][1]["bb"];
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(Rc::new(Lisa {
        support_sp: n(&d["namedTalents"][0]["bb"], "sp_recovery_per_sec", 0.0),
        fragile: n(t1, "damage_scale", 1.0) - 1.0,
        boost: val("scale_delta_to_one", 1.0),
        heal_ratio: val("attack@atk_to_hp_recovery_ratio", 0.0),
        // talent(chess, -1): the module blackboard, elite pieces only
        module_sp: if d["golden"] == true {
            n(&d["moduleTalents"], "sp_recovery_per_sec", 0.0)
        } else {
            0.0
        },
        fox,
    }));
    Ok(())
}

fn kit(b: &Battle, i: usize) -> Option<Lisa> {
    b.actors()[i].unit_config::<Lisa>().cloned()
}

fn isolated(a: &simcore_engine::engine::Actor) -> bool {
    a.buffs.iter().any(|x| x.flags["isolated"] == true)
}

fn timed(key: &str, left: f64, source: Option<usize>, mods: Value) -> Buff {
    let mut buff = Buff::new(key, mods);
    buff.left = left;
    buff.source = source;
    buff
}

fn fox_key(i: usize) -> String {
    format!("lisa:fox:{}", i + 1)
}

/// 技力光环·辅助: SP recovery for Supporters, held each frame while she is up. The strongest source counts.
fn sp_aura(b: &mut Battle, i: usize, value: f64) {
    let on = b.actors()[i].alive && !b.actors()[i].hidden;
    let allies = if on { allies_for(b, i) } else { Vec::new() };
    let candidates: Vec<usize> = b.ally_indices().collect();
    b.lease_strongest(
        candidates,
        SP_AURA,
        i,
        value,
        |b, j| {
            let a = &b.actors()[j];
            allies.contains(&j) && a.is_operator() && a.profession() == Some("SUPPORT")
        },
        |_, _| json!({"spRecoveryFlat": value}),
    );
}

/// 画地为牢: Fragile on each 停顿 enemy in range, from the frame it qualifies to the frame it does not.
/// Stronger while S3 runs, so it is granted anew when the skill starts or ends.
/// With several sources the strongest Fragile counts.
fn fragile_aura(b: &mut Battle, i: usize, k: &Lisa) {
    let a = &b.actors()[i];
    let on = a.alive && !a.hidden;
    let v = k.fragile * if a.active { k.boost } else { 1.0 };
    let enemies: Vec<usize> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
    let last = b.actor_mut(i).content_mut().get_or_default::<FragileValue>();
    let changed = last.0.is_some_and(|x| (x - v).abs() > 1e-12);
    last.0 = Some(v);
    if changed {
        b.lease_status(enemies.clone(), Status::Fragile, i, v, |_, _| false);
    }
    b.lease_status(enemies, Status::Fragile, i, v, |b, e| {
        let x = &b.actors()[e];
        on && x.alive
            && !x.hidden
            && !x.is_target_free()
            && b.in_current_range(i, e)
            && x.buffs.iter().any(|f| f.status_key() == "sluggish")
    });
}

/// The Fragile value the talent aura granted last (fragile_aura).
#[derive(Debug, Default)]
struct FragileValue(Option<f64>);

/// S3 狐火渺然: sluggish on enemies in range and healing for allies in the skill grid. Both are held each
/// frame and end the frame a target leaves or the skill ends. The healing is HP regeneration of
/// ATK × ratio, its value renewed every second; each source of it counts.
fn fox_tick(b: &mut Battle, i: usize, k: &Lisa, grid: &Range) {
    let a = &b.actors()[i];
    let on = a.alive && !a.hidden && a.active;
    let enemies: Vec<usize> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
    b.lease_timed_status(i, enemies, Status::Sluggish, |b, e| {
        let x = &b.actors()[e];
        on && x.alive && !x.hidden && !x.is_target_free() && b.in_current_range(i, e)
    });
    if !(k.heal_ratio > 0.0) {
        return;
    }
    let key = fox_key(i);
    let allies: Vec<usize> = b.ally_indices().collect();
    b.lease_aura(
        allies,
        &key,
        None,
        Some(i),
        |b, j| {
            let a = &b.actors()[j];
            on && a.alive && !a.hidden && !a.device && (j == i || !isolated(a)) && b.inside_range(i, j, grid)
        },
        || {
            // The heal over time does nothing at once. Each recipient waits
            // one full interval, including after leaving and re-entering.
            let mut buff = timed(&key, f64::INFINITY, Some(i), Value::Null);
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: k.heal_ratio,
                tick: |b, j, old| {
                    let Some(i) = old.source else { return };
                    let v = b.actors()[i].s.atk * old.ticker.as_ref().unwrap().data;
                    let mut buff = timed(&old.key, f64::INFINITY, Some(i), json!({"hpRegen": v}));
                    buff.seq = old.seq;
                    buff.ticker = old.ticker;
                    b.actor_mut(j).put(buff);
                },
            });
            buff
        },
    );
}

fn install_owner(b: &mut Battle, owner: usize) {
    // talents install in order (技力光环·辅助, 画地为牢), then the kit's module aura.
    let i = owner;
    let Some(k) = kit(b, i) else {
        return;
    };
    let auras = k.clone();
    b.hooks_mut().on_tick.on_owned(owner, 0, false, move |b, _| {
        if auras.support_sp > 0.0 {
            sp_aura(b, i, auras.support_sp);
        }
        if let Some(grid) = &auras.fox {
            fox_tick(b, i, &auras, grid);
        }
        if auras.fragile > 0.0 {
            fragile_aura(b, i, &auras);
        }
    });
    if k.module_sp > 0.0 {
        let sp = k.module_sp;
        b.every_owned_effect(owner, AURA_IV, false, move |b| {
            if b.actors()[i].alive && b.range_has(i, false, 1) {
                b.actor_mut(i).put(timed(
                    "lisa:module",
                    AURA_DUR,
                    None,
                    json!({"spRecoveryFlat": sp}),
                ));
            }
            true
        });
    }
}
