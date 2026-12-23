use super::*;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, hooks::Hooks};
use std::rc::Rc;
const SPIKE_OBSERVER: &str = "bubble:spikeObserver";
pub(super) const SKILLS: &[&str] = &["skcom_def_up[2]", "skchr_bubble_2"];
#[derive(Debug, Clone, Copy)]
struct Bubble {
    cut: f64,
    /// The hit applies a final ATK factor, or a percentage reduction without layer data.
    cut_mod: (&'static str, f64),
    duration: f64,
    blocking: f64,
    counter: f64,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"][0]["bb"];
    push_mod(&mut s.mods, "defPct", n(&d["skill"]["bb"], "def", 0.));
    let bb = &d["skill"]["bb"];
    if s.id == SKILLS[1] {
        s.attack.enabled = true;
        s.attack.no_attack = true;
        push_mod(&mut s.mods, "taunt", n(bb, "taunt_level", 0.));
    }
    // Holds the talent's place ahead of the bond and equipment passives.
    u.talents.push(Talent::Permanent {
        key: SPIKE_OBSERVER.into(),
        mods: Vec::new(),
    });
    u.install_owned_hooks = Some(install_bubble);
    let cut = n(t, "atk", 0.);
    u.kit_config = Some(Rc::new(Bubble {
        cut,
        cut_mod: crate::layers::passive_layer_mod(d, "天赋 1", "atk", Some(cut))
            .unwrap_or(("atkPct", cut)),
        duration: n(t, "duration", 5.),
        blocking: n(&d["traitBb"], "def", 0.),
        counter: n(bb, "atk_scale", 0.),
    }));
    Ok(())
}
fn spike(b: &mut Battle, i: usize, _: &Buff, d: &DamageEvent, _: f64, _: bool) {
    let Some(j) = d.source else { return };
    let c = *b.actors()[i].unit_config::<Bubble>().unwrap();
    let e = &b.actors()[j];
    if !b.actors()[i].alive
        || !e.is_enemy()
        || !e.alive
        // Bubble weakens any targetable attacker, even one in the
        // air outside her normal attack profile. An invisible or
        // otherwise untargetable attacker escapes the penalty.
        || e.hidden
        || e.flag(Flag::Untargetable)
        || e.stealthed()
        || c.cut >= 0.
    {
        return;
    }
    let mut mods = serde_json::Map::new();
    mods.insert(c.cut_mod.0.into(), c.cut_mod.1.into());
    let mut buff = Buff::new("bubble:spike", serde_json::Value::Object(mods));
    buff.left = c.duration;
    buff.source = Some(i);
    if let Some(prev) = e.buffs.iter().find(|v| v.key == buff.key) {
        buff.left = buff.left.max(prev.left);
        buff.seq = prev.seq;
        buff.source = prev.source;
    }
    b.actor_mut(j).put(buff);
}
fn guard(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(cfg) = a.unit_config::<Bubble>() else {
        return;
    };
    let (want, has) = (
        a.alive && a.is_blocking() && cfg.blocking != 0.,
        a.buffs.iter().any(|x| x.key == "bubble:guard"),
    );
    if want && !has {
        let v = Buff::new("bubble:guard", serde_json::json!({"defPct":cfg.blocking}));
        b.actor_mut(i).put(v);
    } else if !want && has {
        b.actor_mut(i).remove("bubble:guard");
    }
}
pub(super) fn install(h: &mut Hooks) {
    // Tick zero captures the roster before owner hooks are installed.
    h.on_roster_setup.on(0, false, |b| {
        for i in 0..b.operator_count() {
            install_spike(b, i);
        }
    });
}

fn install_spike(b: &mut Battle, i: usize) {
    if let Some(installed) = b.actors()[i]
        .buffs()
        .iter()
        .find(|buff| buff.key == SPIKE_OBSERVER && buff.injury.observe.is_none())
    {
        let mut observer = Buff::new(SPIKE_OBSERVER, Value::Null);
        observer.seq = installed.seq;
        observer.persist = true;
        observer.injury.observe = Some(spike);
        b.actor_mut(i).put(observer);
    }
}

fn install_bubble(b: &mut Battle, i: usize) {
    install_spike(b, i);
    let blocks = b.actors()[i].unit_config::<Bubble>().unwrap().blocking != 0.;
    let h = b.hooks_mut();
    if blocks {
        h.on_tick
            .on_owned(i, 0, false, |b, _| guard(b, b.hook_owner().unwrap()));
        h.on_battle_start
            .on_owned(i, 0, false, |b| guard(b, b.hook_owner().unwrap()));
        h.on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                guard(b, i);
            }
        });
    }
    h.on_skill_open.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) || k.id != SKILLS[1] {
            return;
        }
        let mut buff = Buff::new("bubble:counter", Value::Null);
        buff.injury.observe = Some(|b, i, _, d, _, _| {
            let Some(j) = d.source else { return };
            let a = &b.actors()[i];
            if !a.alive || !b.actors()[j].is_enemy() || !b.actors()[j].alive {
                return;
            }
            let amount = a.defense() * a.unit_config::<Bubble>().unwrap().counter;
            let mut hit = DamageEvent::new(Some(i), DamageType::Phys, amount);
            hit.is_skill = true;
            hit.can_dodge = false;
            hit.ignore_select = true;
            hit.tags.push("counter");
            b.deal_damage(j, hit);
        });
        b.actor_mut(i).put(buff);
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).remove("bubble:counter");
        }
    });
}
