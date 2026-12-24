use super::*;
use simcore_engine::engine::{AttackType, AuraClock, Battle, Buff, hooks::Hooks};
pub(super) const SKILLS: &[&str] = &["skchr_alga_1", "skchr_alga_2"];
const MARK: &str = "alga_2";
#[derive(Debug)]
struct Alga {
    grid: Range,
    base: f64,
    elite: f64,
    talent_scale: f64,
    duration: f64,
    taunt: f64,
    s2: bool,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let k = &d["skill"];
    let bb = &k["bb"];
    let t = &d["namedTalents"][0];
    let s2 = s.id == SKILLS[1];
    s.attack.enabled = true;
    if s2 {
        push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
        s.range = grid(&k["rangeGrid"]);
    } else {
        s.kind = instant_kind(s.charges);
        s.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        s.attack.hits = Some(2);
    }
    u.kit_config = Some(std::sync::Arc::new(Alga {
        grid: grid(&t["rangeGrid"]).unwrap_or_default(),
        base: n(&t["bb"], "alga[atk_up].atk", 0.),
        elite: n(&t["bb"], "alga[check_enemy].atk", 0.),
        talent_scale: n(bb, "talent_scale", 1.),
        duration: n(bb, "attack@debuff_duration", 0.),
        taunt: n(bb, "attack@taunt_level", 0.),
        s2,
    }));
    Ok(())
}
fn elite(b: &Battle, i: usize) -> bool {
    let actor = &b.actors()[i];
    actor.is_alive()
        && (actor.is_boss()
            || actor
                .enemy_definition()
                .is_some_and(|e| matches!(e.rank.as_str(), "BOSS" | "ELITE")))
}
/// Talent 先声夺人: operators in her talent grid gain ATK, and more while an elite or boss is in her
/// attack range (untargetable ones too) or blocked by her. The condition is checked at once and then
/// every 0.1 s; the ATK buff is replaced when its value changes and ends when the ally leaves the grid.
/// Each Alga checks separately, but only the strongest ATK buff counts.
fn aura(b: &mut Battle, i: usize) -> f64 {
    let a = &b.actors()[i];
    let c = a.unit_config::<Alga>().unwrap();
    let on = a.is_alive() && !a.is_hidden();
    let inside: Option<Vec<(usize, usize)>> = on.then(|| {
        allies_for(b, i)
            .into_iter()
            .filter(|&j| !b.actors()[j].is_hidden() && b.actors()[j].is_operator() && b.inside_range(i, j, &c.grid))
            .map(|j| (i, j))
            .collect()
    });
    let now = b.time();
    let state = b.revision();
    let clock = |_| AuraClock { first: 0., interval: 0.1 };
    let (due, next) = b.sample_aura(i, AURA, now, inside.as_deref(), clock, state);
    let mut values = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Granted>().0);
    let gone: Vec<usize> =
        values.keys().copied().filter(|j| !inside.as_ref().is_some_and(|v| v.contains(&(i, *j)))).collect();
    for j in gone {
        values.remove(&j);
        b.withdraw_strongest(j, AURA, i);
    }
    if !due.is_empty() {
        let a = &b.actors()[i];
        let c = a.unit_config::<Alga>().unwrap();
        let check = c.elite != 0.
            && (b.aura_enemies_in_range(i, false).into_iter().any(|j| elite(b, j))
                || b.actors()[i].blocked_enemies().iter().any(|&j| elite(b, j)));
        let pct = (c.base + if check { c.elite } else { 0. }).abs()
            * if c.s2 && a.active { c.talent_scale } else { 1. };
        for (_, j) in due {
            if values.get(&j).is_some_and(|&v| (v - pct).abs() <= 1e-12) {
                continue;
            }
            if values.insert(j, pct).is_some() {
                b.withdraw_strongest(j, AURA, i);
            }
            b.apply_strongest(j, AURA, f64::INFINITY, pct, serde_json::json!({"atkPct": pct}), Some(i));
        }
    }
    b.actor_mut(i).content_mut().get_or_default::<Granted>().0 = values;
    next
}
const AURA: &str = "alga:aura";
/// The bonus she gives each operator.
#[derive(Debug, Default)]
struct Granted(std::collections::BTreeMap<usize, f64>);
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Alga>()
            .is_some_and(|c| !c.grid.is_empty() && (c.base != 0. || c.elite != 0.))
        {
            b.hooks_mut().on_tick.when(i, 0, Watch::ANYONE, move |b, _| aura(b, i));
        }
    });
    h.on_damage_applied.on(0, false, |b, j, d, _, _| {
        let Some(i) = d.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Alga>() else {
            return;
        };
        if !c.s2
            || !b.actors()[i].active
            || !b.actors()[j].is_alive()
            || !b.actors()[j].is_enemy()
            || d.kind != DamageType::Phys
            || d.attack_type != AttackType::Normal
        {
            return;
        }
        let (dur, taunt) = (c.duration, c.taunt);
        b.status(i, j, Status::Sluggish, dur);
        // Each hit extends the mark on the target, shared by every Alga. Only its start moves this Alga's taunt here
        // from any other enemy, so the taunt is not renewed while she keeps hitting. It adds to other sources' taunt.
        let put = |b: &mut Battle, key: &str, mods| {
            let mut buff = Buff::new(key, mods);
            buff.left = dur;
            buff.source = Some(i);
            b.actor_mut(j).put(buff);
        };
        let extends = b.actors()[j].buffs().iter().any(|v| v.key == MARK);
        put(b, MARK, serde_json::Value::Null);
        if extends {
            return;
        }
        let taunt_key = format!("alga_2[taunt]:{i}");
        for k in 0..b.actors().len() {
            if b.actors()[k].buffs().iter().any(|v| v.key == taunt_key) {
                b.actor_mut(k).remove(&taunt_key);
            }
        }
        put(b, &taunt_key, serde_json::json!({"taunt": taunt}));
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, _| {
        if b.actors()[i].unit_config::<Alga>().is_none() {
            return;
        }
        let mut best = None;
        for j in b.attack_range_candidates(i) {
            if elite(b, j)
                && best.is_none_or(|k: usize| {
                    b.actors()[j].attack() > b.actors()[k].attack() + 1e-9
                        || ((b.actors()[j].attack() - b.actors()[k].attack()).abs() <= 1e-9
                            && j < k)
                })
            {
                best = Some(j)
            }
        }
        if let Some(j) = best {
            *targets = vec![j];
        }
    });
}
