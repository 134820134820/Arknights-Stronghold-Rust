use super::*;
use serde_json::json;
use simcore_engine::engine::Buff;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_snakek_2", "skcom_def_up[2]"];

#[derive(Debug)]
struct BlockingDefense(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0];
    let tb = &d["traitBb"];
    let t = &talent["bb"];
    let val = |key, default| n(bb, key, default);
    let def = val("def", 0.0);
    if skill.id == "skchr_snakek_2" {
        push_mod(&mut skill.mods, "defPct", def);
        push_mod(&mut skill.mods, "blockCnt", val("block_cnt", 0.0));
        push_mod(
            &mut skill.mods,
            "hpRegenRatio",
            val("hp_recovery_per_sec_by_max_hp_ratio", 0.0),
        );
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
    } else if def != 0.0 {
        push_mod(&mut skill.mods, "defPct", def);
    }
    unit.talents.push(Talent::Permanent {
        key: "talent:snakek_def".into(),
        mods: vec![("defPct".into(), n(t, "def", 0.0))],
    });
    let def = n(tb, "def", 0.0);
    if def > 0.0 {
        unit.kit_config = Some(Rc::new(BlockingDefense(def)));
    }
    Ok(())
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<BlockingDefense>().is_none() {
            return;
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let actor = b.actor_mut(i);
            let def = actor.unit_config::<BlockingDefense>().unwrap().0;
            let want = actor.is_alive() && actor.is_blocking();
            let has = actor.buffs().iter().any(|b| b.key == "trait:snakek_block");
            if want && !has {
                actor.put(Buff::new("trait:snakek_block", json!({"defPct": def})));
            } else if !want && has {
                actor.remove("trait:snakek_block");
            }
        });
    });
}
