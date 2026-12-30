use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Battle};

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[2]", "skchr_skgoat_2"];

/// S2: an aura that applies Sluggish for `sluggish` seconds to every enemy in range, at once when it enters
/// and then every `interval`. The seconds are her trait's plus her first talent's.
#[derive(Clone, Copy, Debug)]
struct Quicksand {
    interval: f64,
    sluggish: f64,
}

/// The aura's name for its per-enemy clocks (aura.rs).
const AURA: &str = "skgoat:s2-aura";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    if skill.id == "skchr_skgoat_2" {
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
        let interval = val("interval", 0.);
        let own = val("sluggish", 0.);
        let sluggish = n(tb, "sluggish", own) + n(t, "sluggish", 0.);
        if !(interval > 0.) || !(own > 0.) {
            return Err(format!("{}: skchr_skgoat_2 needs interval and sluggish", unit.id));
        }
        unit.kit_config = Some(std::sync::Arc::new(Quicksand { interval, sluggish }));
        unit.install_owned_hooks = Some(install);
    } else {
        attack_bonus(skill, bb);
    }
    let extra = n(t, "sluggish", 0.0);
    if extra > 0.0 {
        unit.profile.status = Some(status(Status::Sluggish, n(tb, "sluggish", 0.8) + extra));
    }
    Ok(())
}

fn install(b: &mut Battle, owner: usize) {
    b.hooks_mut().on_tick.when(owner, 0, Watch::ANYONE, move |b, now| {
        let i = owner;
        let a = &b.actors()[i];
        if !a.alive || a.hidden || !a.active {
            b.aura_foes(i, AURA, false, |_| false);
            b.stop_pulses(i, AURA);
            return ON_CHANGE;
        }
        let c = *a.unit_config::<Quicksand>().unwrap();
        let inside = b.aura_foes(i, AURA, true, |e| !e.is_target_free());
        let due = b.pulse_targets(i, AURA, now, &inside, Cadence::immediate(c.interval));
        for j in due {
            b.status(i, j, Status::Sluggish, c.sluggish);
        }
        b.next_pulse(i, AURA)
    });
}
