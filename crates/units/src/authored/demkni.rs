use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_demkni_1", "skchr_demkni_2", "skchr_demkni_3"];

const DT: f64 = 1. / 30.;
const AURA_INTERVAL: f64 = 0.25;
// skchr_demkni_2 Heal ability _preDelay.
const MEDICINE_DELAY: f64 = 0.533;
const SUIT: &str = "saria:suit";

#[derive(Debug)]
struct Saria {
    grid: Range,
    heal_scale: f64,
    medicine: Option<f64>,
    move_mul: f64,
    arts_taken: f64,
    suit_interval: f64,
    suit_cap: usize,
    suit_atk: f64,
    suit_def: f64,
    heal_sp: f64,
    module_threshold: f64,
    module_heal: f64,
}

#[derive(Debug, Default)]
struct SariaState {
    deployed_at: f64,
    aura_elapsed: f64,
    heal_elapsed: f64,
    last_medicine: Option<f64>,
    /// The S2 heal waiting out its pre-delay: the cast's number, cleared if she is stunned meanwhile.
    pending_medicine: Option<u32>,
    medicine_casts: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let suit = &d["namedTalents"][0]["bb"];
    let tb = &d["traitBb"];
    let area = grid(&raw["rangeGrid"]).unwrap_or_else(|| vec![[0, 0]]);
    if skill.id == "skchr_demkni_1" {
        skill.kind = instant_kind(skill.charges);
        skill.rule = SkillTrigger::Default;
        skill.trigger_allies = true;
        skill.trigger_range = Some(area.clone());
        skill.range = Some(area.clone());
        skill.attack.enabled = true;
        skill.attack.damage = Some(DamageType::Heal);
        skill.attack.projectile = Some(Projectile::None);
        skill.attack.heal_scale = Some(n(bb, "heal_scale", 1.0));
        skill.attack.heal_hp_at_most = Some(0.5);
    }
    let medicine = (skill.id == SKILLS[1]).then(|| n(bb, "heal_scale", 1.0));
    if medicine.is_some() {
        // skchr_demkni_2 "治疗附近一定范围内的所有友军": the cast itself is a Heal ability (AdvancedSelector ALLY,
        // _limitTargetNum 0, _preDelay 0.533), not a skill attack on an enemy; the kit casts it from the battle tick
        // when an injured ally is in range and heals on skill open.
        skill.kind = SkillKind::Instant;
        skill.rule = SkillTrigger::Default;
        skill.range = Some(area.clone());
        skill.attack.enabled = false;
    }
    unit.kit_config = Some(Rc::new(Saria {
        grid: area,
        heal_scale: n(bb, "attack@heal_scale", 0.0),
        medicine,
        move_mul: (1.0 + n(bb, "demkni_s_3.move_speed", 0.0)).max(0.0),
        arts_taken: n(bb, "demkni_s_3.damage_scale", 1.0),
        suit_interval: n(suit, "interval", 20.0).max(1.0),
        suit_cap: n(suit, "max_stack_cnt", 5.0).max(1.0) as usize,
        suit_atk: n(suit, "atk", 0.0),
        suit_def: n(suit, "def", 0.0),
        heal_sp: n(&d["namedTalents"][1]["bb"], "sp", 0.0),
        module_threshold: n(tb, "hp_ratio", 0.0),
        module_heal: n(tb, "heal_scale", 0.0),
    }));
    let resistance = n(tb, "damage_resistance", 0.0);
    if resistance > 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "saria:moduleY".into(),
            mods: vec![("dmgTakenMul".into(), 1.0 - resistance)],
        });
    }
    unit.install_owned_hooks = Some(install_saria);
    Ok(())
}

fn charge_suit(b: &mut Battle, i: usize) {
    let unit = &b.actors()[i];
    if !unit.alive || unit.hidden {
        return;
    }
    let cfg = unit.unit_config::<Saria>().unwrap();
    let state = unit.content.get::<SariaState>().unwrap();
    let stacks = (((b.time() - state.deployed_at + 1e-6) / cfg.suit_interval).floor() as usize)
        .min(cfg.suit_cap);
    if stacks > 0
        && !unit
            .buffs
            .iter()
            .any(|buff| buff.key == SUIT && buff.stacks == stacks)
    {
        let mut buff = Buff::new(SUIT, json!({"atkPct":cfg.suit_atk,"defPct":cfg.suit_def}));
        buff.stacks = stacks;
        b.actor_mut(i).put(buff);
    }
}

fn calcify(b: &mut Battle, i: usize) {
    let state = b.actor_mut(i).content_mut().get_or_default::<SariaState>();
    state.aura_elapsed += DT;
    state.heal_elapsed += DT;
    let aura = state.aura_elapsed >= AURA_INTERVAL - 1e-9;
    let heal = state.heal_elapsed >= 1.0 - 1e-9;
    if aura {
        state.aura_elapsed = 0.0;
        let cfg = b.actors()[i].unit_config::<Saria>().unwrap();
        let targets = b.side_units_in_grid(i, Some(&cfg.grid), Some(true), 0, false);
        let mods = json!({"artsTakenMul":cfg.arts_taken,"moveMul":cfg.move_mul});
        for j in targets {
            let mut buff = Buff::new("saria:calcify", mods.clone());
            buff.left = 0.5;
            b.actor_mut(j).put(buff);
        }
    }
    if heal {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<SariaState>()
            .heal_elapsed -= 1.0;
        let cfg = b.actors()[i].unit_config::<Saria>().unwrap();
        let amount = b.actors()[i].s.atk * cfg.heal_scale;
        if amount > 0.0 {
            for j in b.side_units_in_grid(i, Some(&cfg.grid), Some(false), 0, false) {
                if b.needs_ally_heal(i, j) {
                    b.heal(i, j, amount, false);
                }
            }
        }
    }
}

fn install_saria(b: &mut Battle, i: usize) {
    b.every_owned_effect(i, 1.0, false, move |b| {
        charge_suit(b, i);
        true
    });
    let cfg = b.actors()[i].unit_config::<Saria>().unwrap();
    let (sp, medicine, low_hp) = (
        cfg.heal_sp,
        cfg.medicine.is_some(),
        cfg.module_heal > 1.0 && cfg.module_threshold > 0.0,
    );
    let hooks = b.hooks_mut();
    if sp > 0.0 {
        hooks
            .on_heal
            .on_owned(i, -10, false, |b, source, j, amount, opts| {
                let i = b.hook_owner().unwrap();
                if source == Some(i) && !opts.regen && *amount > 0.0 {
                    let sp = b.actors()[i].unit_config::<Saria>().unwrap().heal_sp;
                    b.gain_skill_points(j, sp, SpSource::Talent, SpGainOptions::default());
                }
            });
    }
    if medicine {
        hooks.on_tick.on_owned(i, 0, false, |b, now| {
            let i = b.hook_owner().unwrap();
            if !b.actors()[i].can_act() {
                if let Some(state) = b.actor_mut(i).content_mut().get_mut::<SariaState>() {
                    state.pending_medicine = None;
                }
            }
            let a = &b.actors()[i];
            if let Some(cfg) = a.unit_config::<Saria>()
                && cfg.medicine.is_some()
                && a.can_act()
                && !a.flag(Flag::Silence)
                && b.skill_ready(i)
                && a.content
                    .get::<SariaState>()
                    .and_then(|s| s.last_medicine)
                    .is_none_or(|last| now - last >= a.interval() - 1e-9)
            {
                let allies = b.side_units_in_grid(i, Some(&cfg.grid), Some(false), 0, false);
                if allies
                    .into_iter()
                    .any(|j| b.synced_heal_target(i, j).is_some())
                {
                    b.activate_ready_skill(
                        i,
                        simcore_engine::engine::SkillActivation::StoredCharge,
                    );
                }
            }
        });
    }
    if low_hp {
        hooks
            .on_heal
            .on_owned(i, 0, false, |b, source, j, amount, opts| {
                let i = b.hook_owner().unwrap();
                let cfg = b.actors()[i].unit_config::<Saria>().unwrap();
                if source == Some(i) && !opts.regen && b.actors()[j].hp_below(cfg.module_threshold)
                {
                    *amount *= cfg.module_heal;
                }
            });
    }
    hooks.on_skill_open.on_owned(i, 0, false, |b, i, skill| {
        if skill.id == SKILLS[1] && b.hook_owner() == Some(i) {
            let now = b.time();
            let state = b.actor_mut(i).content_mut().get_or_default::<SariaState>();
            state.last_medicine = Some(now);
            state.medicine_casts += 1;
            let cast = state.medicine_casts;
            state.pending_medicine = Some(cast);
            // skchr_demkni_2 Heal ability _preDelay 0.533: the heal lands after the cast animation if she is still up
            // and was not stunned meanwhile.
            b.after_effect(MEDICINE_DELAY, false, move |b| {
                let pending = b.actors()[i]
                    .content()
                    .get::<SariaState>()
                    .and_then(|s| s.pending_medicine);
                if let Some(state) = b.actor_mut(i).content_mut().get_mut::<SariaState>() {
                    state.pending_medicine = None;
                }
                if pending == Some(cast) && b.actors()[i].alive && !b.actors()[i].hidden {
                    medicine_heal(b, i);
                }
            });
        }
    });
    install_saria_skills(b, i);
}

// Every ally in her range that can take the heal, lowest HP ratio first.
fn medicine_heal(b: &mut Battle, i: usize) {
    let cfg = b.actors()[i].unit_config::<Saria>().unwrap();
    let Some(scale) = cfg.medicine else {
        return;
    };
    let amount = b.actors()[i].attack() * scale;
    let mut allies: Vec<_> = b
        .side_units_in_grid(i, Some(&cfg.grid), Some(false), 0, false)
        .into_iter()
        .filter_map(|j| {
            b.synced_heal_target(i, j)
                .map(|ratio| (j, ratio, b.actors()[j].deployment()))
        })
        .collect();
    allies.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
    for (j, _, _) in allies {
        b.heal(i, j, amount, false);
    }
}

fn install_saria_skills(b: &mut Battle, i: usize) {
    let hooks = b.hooks_mut();
    hooks.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let time = b.time();
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<SariaState>()
                .deployed_at = time;
        }
    });
    hooks.on_skill_open.on_owned(i, 0, false, |b, i, skill| {
        if skill.id == "skchr_demkni_3" && b.hook_owner() == Some(i) {
            let state = b.actor_mut(i).content_mut().get_or_default::<SariaState>();
            state.aura_elapsed = AURA_INTERVAL;
            state.heal_elapsed = 0.0;
        }
    });
    hooks.on_skill_tick.on_owned(i, 0, false, |b, i, skill| {
        if skill.id == "skchr_demkni_3" && b.hook_owner() == Some(i) {
            calcify(b, i);
        }
    });
}
