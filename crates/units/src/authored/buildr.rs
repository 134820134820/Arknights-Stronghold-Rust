use super::*;
use serde_json::{Map, json};
use simcore_engine::engine::{Battle, Buff, hooks::Hooks};

const S1: &str = "skcom_charge_cost[3]";
const S2: &str = "skchr_buildr_2";
const SKILL_BUFF: &str = "buildr:s2";
pub(super) const SKILLS: &[&str] = &[S1, S2];

#[derive(Debug)]
struct Engineering {
    cost: f64,
    atk: [f64; 2],
    def: [f64; 2],
    interval: f64,
    packet: f64,
}

#[derive(Debug, Default)]
struct CastState {
    cast_once: bool,
    periodic: bool,
    elapsed: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key| n(bb, key, 0.0);
    if skill.id == S1 {
        skill.kind = SkillKind::Instant;
        skill.rule = SkillTrigger::SpFull;
        skill.start.push(SkillStart::Dp(val("cost")));
    } else {
        // Use the native skill clock and cleanup. Infinity on later casts never
        // expires, and both versions lock SP until the ongoing skill ends.
        skill.kind = SkillKind::Duration;
        unit.kit_config = Some(std::sync::Arc::new(Engineering {
            cost: val("cost"),
            atk: [val("atk"), val("buildr_s_2[b].atk")],
            def: [val("def"), val("buildr_s_2[b].def")],
            interval: val("buildr_s_2[b].interval"),
            packet: val("buildr_s_2[b].cost"),
        }));
        unit.init_actor_state = Some(|state| state.insert(CastState::default()));
    }
    let atk = n(tb, "atk", 0.0);
    let def = n(tb, "def", 0.0);
    if atk != 0.0 || def != 0.0 {
        unit.talents.push(Talent::WhileBlocking {
            key: "buildr:block".into(),
            mods: vec![("atkPct".into(), atk), ("defPct".into(), def)],
        });
    }
    let after = n(t, "interval", 0.0);
    let hp = n(t, "max_hp", 0.0);
    if hp > 0.0 && after > 0.0 {
        if skill.id == S2 {
            unit.install_owned_hooks = Some(install_engineering);
        }
        unit.talents.push(Talent::AfterDeployment {
            key: "buildr:hp".into(),
            after,
            mods: vec![("hpPct".into(), hp)],
        });
    }
    Ok(())
}

fn start_engineering(battle: &mut Battle, i: usize, skill: &SkillContent) {
    if skill.id != S2 {
        return;
    }
    let actor = battle.actor_mut(i);
    let Some(config) = actor.unit_config::<Engineering>() else {
        return;
    };
    let (cost, atk, def) = (config.cost, config.atk, config.def);
    let state = actor.content_mut().get_mut::<CastState>().unwrap();
    let variant = usize::from(state.cast_once);
    state.periodic = state.cast_once;
    state.cast_once = true;
    state.elapsed = 0.0;
    if state.periodic {
        actor.set_skill_time_left(None);
    }
    let mut modifiers = Map::new();
    if atk[variant] != 0.0 {
        modifiers.insert("atkPct".into(), json!(atk[variant]));
    }
    if def[variant] != 0.0 {
        modifiers.insert("defPct".into(), json!(def[variant]));
    }
    battle.add_dp(i, cost);
    if !modifiers.is_empty() {
        let mut buff = Buff::new(SKILL_BUFF, Value::Object(modifiers));
        buff.source = Some(i);
        battle.actor_mut(i).put(buff);
    }
}

fn tick_engineering(battle: &mut Battle, i: usize, skill: &SkillContent) {
    let dt = battle.dt();
    if skill.id != S2 {
        return;
    }
    let actor = battle.actor_mut(i);
    let Some(config) = actor.unit_config::<Engineering>() else {
        return;
    };
    let (interval, packet) = (config.interval, config.packet);
    let state = actor.content_mut().get_mut::<CastState>().unwrap();
    if !state.periodic || interval <= 0.0 || packet <= 0.0 {
        return;
    }
    state.elapsed += dt;
    let mut packets = 0;
    while state.elapsed + 1e-9 >= interval && packets < 8 {
        state.elapsed -= interval;
        packets += 1;
    }
    // Each DP packet is clamped to the limit on its own.
    for _ in 0..packets {
        battle.add_dp(i, packet);
    }
}

fn clear_engineering(battle: &mut Battle, i: usize) {
    let actor = battle.actor_mut(i);
    if let Some(state) = actor.content_mut().get_mut::<CastState>() {
        state.periodic = false;
        state.elapsed = 0.0;
        actor.remove(SKILL_BUFF);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_skill_open.on(0, false, start_engineering);
    hooks.on_skill_tick.on_kit::<Engineering>(tick_engineering);
    hooks
        .on_before_skill_cleanup
        .on(0, false, clear_engineering);
}

fn install_engineering(b: &mut Battle, owner: usize) {
    let hooks = b.hooks_mut();
    hooks.on_deploy.on_owned(owner, 0, false, |battle, i, _| {
        // Use count is deployment-local; the delayed HP talent separately
        // uses the native timer's deployment sequence check.
        if battle.hook_owner() == Some(i)
            && let Some(state) = battle.actor_mut(i).content_mut().get_mut::<CastState>()
        {
            *state = CastState::default();
        }
    });
}
