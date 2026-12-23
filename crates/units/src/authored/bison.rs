use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skcom_def_up[3]", "skchr_bison_2"];

#[derive(Debug)]
struct Cover {
    flat: f64,
    blocking: f64,
    behind: Option<Range>,
    s2: Option<(Range, f64)>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let talent = &d["namedTalents"][0];
    let tb = &d["traitBb"];
    let val = |key, default| n(bb, key, default);
    let mut cover = Cover {
        flat: n(&talent["bb"], "def", 0.0),
        blocking: n(tb, "def", 0.0),
        behind: grid(&talent["rangeGrid"]),
        s2: None,
    };
    if skill.id == "skchr_bison_2" {
        // S2 stops attacks and uses its own grid. The self and ally bonuses use
        // separate blackboard entries, so only the latter becomes an aura.
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
        skill.range = grid(&raw_skill["rangeGrid"])
            .filter(|g| !g.is_empty())
            .or_else(|| skill.trigger_range.clone().filter(|g| !g.is_empty()));
        push_mod(&mut skill.mods, "defPct", val("bison_s_2[self].def", 0.0));
        push_mod(
            &mut skill.mods,
            "taunt",
            val("bison_s_2[self].taunt_level", 0.0),
        );
        if let Some(range) = skill.range.clone() {
            let percent = val("bison_s_2[ally].def", 0.0);
            if percent != 0.0 {
                cover.s2 = Some((range, percent));
            }
        }
    } else {
        push_mod(&mut skill.mods, "defPct", val("def", 0.0));
    }
    unit.kit_config = Some(Rc::new(cover));
    Ok(())
}

fn toggle(battle: &mut Battle, i: usize) {
    let holder = &battle.actors()[i];
    let Some(cover) = holder.unit_config::<Cover>() else {
        return;
    };
    let modifiers = [
        ("bison:self", "defFlat", cover.flat, holder.is_alive()),
        (
            "bison:module",
            "defPct",
            cover.blocking,
            holder.is_alive() && holder.is_blocking(),
        ),
    ];
    let holder = battle.actor_mut(i);
    for (key, stat, value, active) in modifiers {
        let has = holder.buffs().iter().any(|buff| buff.key == key);
        if active && value != 0. && !has {
            holder.put(Buff::new(key, json!({(stat): value})));
        } else if !active && has {
            holder.remove(key);
        }
    }
}

/// One frame of the talent aura (flat DEF for Pioneers and Defenders behind him) or of the S2 aura
/// (DEF multiplier). An ally holds the buff from the frame it is covered to the frame it is not.
/// Several sources of the same aura do not stack: only the strongest counts.
fn hold(battle: &mut Battle, i: usize, behind: bool) {
    let holder = &battle.actors()[i];
    let on = holder.is_alive() && (behind || holder.active);
    let cover = holder.unit_config::<Cover>().unwrap();
    let (grid, amount, key, stat) = if behind {
        (cover.behind.as_ref().unwrap(), cover.flat, "bison:behind", "defFlat")
    } else {
        let (grid, amount) = cover.s2.as_ref().unwrap();
        (grid, *amount, "bison:s2", "defPct")
    };
    let (r, c) = holder.tile();
    let cells: Vec<_> = grid
        .iter()
        .map(|&[dr, dc]| match holder.dir.as_str() {
            "UP" => (r + dc, c - dr),
            "DOWN" => (r - dc, c + dr),
            "LEFT" => (r - dr, c - dc),
            _ => (r + dr, c + dc),
        })
        .collect();
    let allies: Vec<usize> = battle.ally_indices().collect();
    battle.lease_strongest(
        allies,
        key,
        i,
        amount.abs(),
        |battle, j| {
            let ally = &battle.actors()[j];
            // Isolated allies are excluded before the aura's own target tests; the talent for allies behind
            // takes Vanguards (PIONEER) and Guards (WARRIOR).
            if !on || !ally.is_alive() || ally.is_hidden() || ally.is_device() || i == j || ally.is_isolated()
                || (behind && (ally.is_summon() || !matches!(ally.profession(), Some("PIONEER" | "WARRIOR"))))
            {
                return false;
            }
            // A mobile summon counts at the tile where it was created.
            cells.contains(&if ally.is_summon() { ally.home_tile() } else { ally.tile() })
        },
        |_, _| json!({(stat): amount}),
    );
}

pub(super) fn install(hooks: &mut Hooks) {
    // Priority 1: ahead of the default-priority player effects.
    hooks.on_deploy.on(1, false, |b, i, _| toggle(b, i));
    hooks.on_battle_start.on(1, false, |b| {
        for i in 0..b.operator_count() {
            toggle(b, i);
        }
    });
    // Bison's two kit auras install before item timers, last over deployments,
    // and have separate registration slots (talent ahead of skill).
    hooks.install_unit.on(0, false, |b, i| {
        let Some(cover) = b.actors()[i].unit_config::<Cover>() else {
            return;
        };
        let (behind, s2) = (
            cover.flat != 0. && cover.behind.is_some(),
            cover.s2.is_some(),
        );
        // Checked every tick, after the tick listeners of earlier units.
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            if let Some(owner) = b.hook_owner() {
                toggle(b, owner);
            }
        });
        if behind || s2 {
            b.hooks_mut().on_tick.on_owned(i, 0, false, move |b, _| {
                if behind {
                    hold(b, i, true);
                }
                if s2 {
                    hold(b, i, false);
                }
            });
        }
    });
}
