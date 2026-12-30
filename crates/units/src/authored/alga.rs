use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, hooks::Hooks};
pub(super) const SKILLS: &[&str] = &["skchr_alga_1", "skchr_alga_2"];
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
    u.mode_auras = &[AURA];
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
    let grid = c.grid.clone();
    let inside = b.aura_allies(i, AURA, on, |b, j| b.actors()[j].is_operator() && b.inside_range(i, j, &grid));
    let clock = Cadence::immediate(0.1);
    let mut sampled = None;
    let (values, next) = b.sample_aura(i, AURA, &inside, clock, |b, _| *sampled.get_or_insert_with(|| {
        let a = &b.actors()[i];
        let c = a.unit_config::<Alga>().unwrap();
        let check = c.elite != 0.
            && (b.field_foes().any(|(j, e)| !e.hidden && b.in_current_range(i, j) && elite(b, j))
                || b.actors()[i].blocked_enemies().iter().any(|&j| elite(b, j)));
        (c.base + if check { c.elite } else { 0. }).abs()
            * if c.s2 && a.active { c.talent_scale } else { 1. }
    }));
    b.lease_strongest_by(0..b.actors().len(), AURA, i,
        |_, j| values.get(&j).copied(),
        |_, _, pct| serde_json::json!({"atkPct": pct}),
    );
    next
}
const AURA: &str = "alga:aura";
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Alga>()
            .is_some_and(|c| !c.grid.is_empty() && (c.base != 0. || c.elite != 0.))
        {
            b.hooks_mut().on_tick.when(i, 0, Watch::ANYONE, move |b, _| aura(b, i));
        }
    });
    h.on_damage_applied.from_kit::<Alga>(0, false, |b, j, d, _, _| {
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
        // Each hit moves this operator’s taunt to its target. Different operators’ taunts stack.
        let taunt_key = format!("alga_2[taunt]:{i}");
        for k in 0..b.actors().len() {
            if b.actors()[k].buffs().iter().any(|v| v.key == taunt_key) {
                b.actor_mut(k).remove(&taunt_key);
            }
        }
        let mut buff = Buff::new(&taunt_key, serde_json::json!({"taunt": taunt}));
        buff.left = dur;
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, _| {
        if b.actors()[i].unit_config::<Alga>().is_none() {
            return;
        }
        let mut best = None;
        for j in b.attack_range_candidates(i) {
            if best.is_none_or(|k: usize| {
                (elite(b, j), b.actors()[j].attack(), std::cmp::Reverse(j))
                    > (elite(b, k), b.actors()[k].attack(), std::cmp::Reverse(k))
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
