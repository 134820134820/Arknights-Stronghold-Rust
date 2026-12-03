use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Buff, SkillActivation};
use std::rc::Rc;

const S1: &str = "skchr_nothin_1";
pub(super) const SKILLS: &[&str] = &[S1, "skchr_nothin_2"];
const BRANCH: &str = "nothin:branch";

#[derive(Clone, Copy, Debug)]
struct Nothin {
    delay: f64,
    ambush: f64,
    stun: f64,
    aspd: f64,
    dodge: f64,
    block: f64,
    slow: f64,
    slow_duration: f64,
    auto_cast_hp: f64,
}

#[derive(Default, Debug)]
struct Ambush {
    last_hit: f64,
    pending: bool,
    branch: Option<usize>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    let block = n(bb, "block_cnt", 0.);
    if skill.id == S1 {
        if block != 0. {
            unit.talents.push(Talent::Permanent {
                key: "nothin:block".into(),
                mods: vec![("blockCnt".into(), block)],
            });
        }
        skill.rule = SkillTrigger::Never;
        skill.attack.no_attack = true;
        // chess_skill_attributes.tsv skchr_nothin_1 nothin_s_1[active]: BLOCK_CNT FINAL_SCALER fixed 0 (x0).
        push_mod(&mut skill.mods, "blockMul", 0.);
        push_mod(&mut skill.mods, "taunt", n(bb, "taunt_level", 0.));
        push_mod(
            &mut skill.mods,
            "hpRegenRatio",
            n(bb, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        );
    } else {
        skill.kind = SkillKind::Toggle;
        attack_bonus(skill, bb);
    }
    unit.kit_config = Some(Rc::new(Nothin {
        delay: n(talent, "delay", 0.),
        ambush: n(talent, "atk_scale", 1.),
        stun: n(talent, "stun", 0.),
        aspd: n(bb, "attack_speed", 0.),
        dodge: n(bb, "prob", 0.),
        block,
        slow: n(bb, "nothin_s_2[a][attack_speed_down].attack_speed", 0.),
        slow_duration: n(bb, "nothin_s_2[a][attack_speed_down].duration", 0.),
        auto_cast_hp: n(bb, "max_hp_ratio", 0.),
    }));
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    on_kit_tick::<Nothin>(h, |b, _| {
        for i in 0..b.actors().len() {
            let actor = &b.actors()[i];
            if actor.alive
                && !actor.hidden
                && !actor.active
                && let Some(config) = actor.unit_config::<Nothin>()
                && config.auto_cast_hp > 0.
                && actor.hp_ratio() < config.auto_cast_hp - 1e-9
                && actor
                    .unit_content()
                    .and_then(|c| c.skill.as_ref())
                    .is_some_and(|s| s.id == S1)
            {
                b.activate_ready_skill(i, SkillActivation::Explicit);
            }
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Nothin>().is_some() {
            let last_hit = b.time();
            b.actor_mut(i).content_mut().insert(Ambush {
                last_hit,
                ..Default::default()
            });
        }
    });
    h.on_before_attack.on(0, false, |b, i, _, _, _| {
        let Some(delay) = b.actors()[i].unit_config::<Nothin>().map(|c| c.delay) else {
            return;
        };
        let now = b.time();
        let state = b.actor_mut(i).content_mut().get_or_default::<Ambush>();
        state.pending = delay > 0. && now - state.last_hit >= delay - 1e-9;
    });
    h.on_damage_hit.on(0, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        let Some(config) = b.actors()[i].unit_config::<Nothin>().copied() else {
            return;
        };
        if !b.actors()[j].is_enemy()
            || !hit.is_attack
            || hit.attack_type == AttackType::Splash
            || hit.tags.contains(&"chain")
        {
            return;
        }
        let now = b.time();
        let active = b.actors()[i].active;
        let state = b.actor_mut(i).content_mut().get_or_default::<Ambush>();
        let ambush = std::mem::take(&mut state.pending);
        let slow = active && state.branch == Some(0);
        state.last_hit = now;
        if ambush {
            hit.amount *= config.ambush;
            if config.stun > 0. && b.actors()[j].alive {
                b.status(i, j, Status::Stun, config.stun);
            }
        }
        if slow && config.slow != 0. && config.slow_duration > 0. && b.actors()[j].alive {
            let mut buff = Buff::new("nothin:slow", json!({"aspd": config.slow}));
            buff.left = config.slow_duration;
            buff.source = Some(i);
            b.actor_mut(j).put(buff);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let a = &b.actors()[i];
        let Some(config) = a.unit_config::<Nothin>().copied() else {
            return;
        };
        if skill.id == S1 {
            let key = format!("skill:{}", i + 1);
            let mut buff = a
                .buffs()
                .iter()
                .find(|buff| buff.key == key)
                .cloned()
                .unwrap_or_else(|| Buff::new(&key, json!({})));
            buff.flags = json!({"noBlock": true});
            b.actor_mut(i).put(buff);
            return;
        }
        let last = a.content.get::<Ambush>().and_then(|state| state.branch);
        // The previous branch is excluded until the next deployment, with one draw per cast.
        let draw = b.rng_draw();
        let roll = last.map_or((draw * 3.) as usize, |last| {
            (last + 1 + (draw * 2.) as usize) % 3
        });
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Ambush>()
            .branch = Some(roll);
        let mods = match roll {
            1 => json!({"aspd": config.aspd}),
            2 => json!({"dodgePhys": config.dodge, "blockCnt": config.block}),
            _ => return,
        };
        let mut buff = Buff::new(BRANCH, mods);
        buff.source = Some(i);
        b.actor_mut(i).put(buff);
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Nothin>().is_some() {
            b.actor_mut(i).remove(BRANCH);
        }
    });
}
