use simcore_engine::engine::Schedule;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, Flag, hooks::Hooks};

const S1: &str = "skchr_agoat2_1";
const S3: &str = "skchr_agoat2_3";
pub(super) const SKILLS: &[&str] = &[S1, "skchr_agoat2_2", S3];

#[derive(Clone, Copy, Debug)]
struct Agoat {
    ratio: f64,
    mist: f64,
    mist_duration: f64,
    mist_max: usize,
    ash_hp: f64,
    ash_cut: f64,
    ash_scale: f64,
    shots: usize,
    linger: f64,
    recovery: f64,
    veil_scale: f64,
    veil_duration: f64,
}

#[derive(Debug, Default)]
struct Healing {
    applying_secondary: bool,
}

const ASH: &str = "agoat2:ash";
const S1_AURA: &str = "agoat2_s_1[aura]";
/// The talent-2 scale her ash grants were made with (S3 raises it).
#[derive(Debug, Default)]
struct AshScale {
    scale: Option<f64>,
    targets: Vec<(usize, bool)>,
}

/// One 纯烬艾雅法拉's S2 shield: the pool, when it ends and its next
/// 0.1 s check.
#[derive(Debug)]
struct Veil {
    source: usize,
    pool: f64,
    until: f64,
    next: Schedule,
}
const VEIL: &str = "agoat2_s_2";

#[derive(Debug, Default)]
struct Veils(Vec<Veil>);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    u.mode_auras = &[ASH];
    let bb = &d["skill"]["bb"];
    let mist = &d["namedTalents"][0]["bb"];
    let ash = &d["namedTalents"][1]["bb"];
    s.trigger_heal = Some(true);
    let shots = if s.id == S3 {
        // The heal's repeats come from this record, which is required.
        let shots = d["attackWindup"]["skills"][S3]["additionalTimes"]
            .as_u64()
            .ok_or(format!(
                "{S3}: the attack timing record has no additionalTimes"
            ))? as usize
            + 1;
        s.kind = SkillKind::Duration;
        s.range = Some(whole_field_grid());
        s.attack.heal_scale = Some(n(bb, "attack@heal_scale", 1.));
        shots
    } else {
        0
    };
    if s.id == S1 {
        s.kind = SkillKind::Toggle;
        s.rule = SkillTrigger::SpFull;
        s.max_targets = Some(2);
        s.attack.heal_count = Some(2);
        attack_bonus(s, bb);
    } else if s.id != S3 {
        s.kind = SkillKind::Instant;
    }
    u.install_owned_hooks = Some(install_agoat);
    u.kit_config = Some(std::sync::Arc::new(Agoat {
        ratio: u.profile.element_heal_ratio,
        mist: n(mist, "heal_scale", 0.),
        mist_duration: n(mist, "duration", 6.),
        mist_max: (n(mist, "max_stack_cnt", 3.) as usize).max(1),
        ash_hp: n(ash, "max_hp", 0.),
        ash_cut: n(ash, "ep_damage_resistance", 0.),
        ash_scale: if shots > 0 {
            n(bb, "talent_scale", 1.)
        } else {
            1.
        },
        shots,
        linger: n(&d["traitBb"], "attack_speed", 0.),
        recovery: n(bb, "agoat2_s_1[aura].ep_heal_ratio", 0.),
        veil_scale: n(bb, "agoat2_s_2[shield].atk_scale", 5.),
        veil_duration: n(bb, "duration", 12.),
    }));
    Ok(())
}

fn in_grid(b: &Battle, i: usize, j: usize) -> bool {
    let actor = &b.actors()[j];
    actor.is_alive() && !actor.is_hidden() && !actor.is_device()
        && (j == i || !actor.flag(Flag::Isolated)) && b.in_current_range(i, j)
}

fn allies_in_grid(b: &Battle, i: usize) -> Vec<usize> {
    b.ally_indices().filter(|&j| in_grid(b, i, j)).collect()
}

fn secondary_heal(b: &mut Battle, i: usize, j: usize, amount: f64) {
    if b.actors()[j].hp() < b.actors()[j].max_hp() {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Healing>()
            .applying_secondary = true;
        b.heal(i, j, amount, false);
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Healing>()
            .applying_secondary = false;
    }
}

// One tick of the mist buff; the amount scales with its stacks.
// every 纯烬艾雅法拉 adds to the one mist, which stays its first source's
const MIST: &str = "agoat2:mist";
fn mist_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let Some(c) = b.actors()[i].unit_config::<Agoat>().copied() else {
        return;
    };
    let amount = ticker.data * c.mist * buff.stacks as f64;
    b.heal_element(j, amount * c.ratio, None);
    secondary_heal(b, i, j, amount);
}

// S2 when its spell lands: the heal takes its targets at that moment, and the veil goes up.
fn spell(b: &mut Battle, i: usize, skill: &SkillContent) {
    let Some(c) = b.actors()[i].unit_config::<Agoat>().copied() else {
        return;
    };
    if skill.id != SKILLS[1] {
        return;
    }
    for j in allies_in_grid(b, i) {
        if b.actors()[j].heal_free_for(i) {
            continue;
        }
        let atk = b.actors()[i].attack();
        b.heal_element(j, atk * c.ratio, None);
        // The Heal carries the talent attachment even for a patient at full HP.
        b.heal(i, j, atk, false);
    }
    // A running shield is restarted (new pool, extended time,
    // trigger clock from now), else the shield starts.
    let now = b.time();
    let veil = Veil {
        source: i,
        pool: b.actors()[i].attack() * c.veil_scale,
        until: now + c.veil_duration,
        next: Cadence::delayed(VEIL_CHECK).starting(now),
    };
    if b.content().get::<Veils>().is_none() {
        install_veil(b);
    }
    let veils = &mut b.content_mut().get_or_default::<Veils>().0;
    veils.retain(|v| v.source != i);
    veils.push(veil);
}

const VEIL_CHECK: f64 = 0.1;

/// S2's veil: allies in her current range, one veil per source, have element damage absorbed by a
/// shield pool she holds. Every 0.1 s the veil checks whether the skill duration is over and ends if
/// so; it also ends when she leaves.
fn veil_tick(b: &mut Battle, i: usize) {
    let now = b.time();
    let up = b.actors()[i].is_alive() && !b.actors()[i].is_hidden();
    // The first spell creates the pool and installs its shared element hit listener.
    let Some(Veils(veils)) = b.content_mut().get_mut::<Veils>() else {
        return;
    };
    // Expiry still gets one final pass to withdraw this source's leases.
    if !veils.iter().any(|v| v.source == i) {
        return;
    }
    veils.retain_mut(|v| {
        if v.source != i {
            return true;
        }
        if !up {
            return false;
        }
        if v.next.due(now) {
            return now + 1e-9 < v.until;
        }
        true
    });
    let on = veils.iter().any(|v| v.source == i);
    let allies: Vec<_> = b.ally_indices().collect();
    let inside = b.aura_allies(i, VEIL, on, |b, j| b.in_current_range(i, j));
    b.lease_aura(allies, VEIL, None, Some(i), |_, j| inside.contains(&j), || {
        let mut buff = Buff::new(VEIL, Value::Null);
        buff.source = Some(i);
        buff
    });
}

fn install_veil(b: &mut Battle) {
    // Priority -2000: the veil absorbs what is left after the other element damage modifiers.
    b.hooks_mut().on_element_hit.on(-2000, false, |b, j, d| {
        if d.cancel || b.actors()[j].is_enemy() {
            return;
        }
        let holders: Vec<usize> =
            b.actors()[j].buffs().iter().filter(|f| f.key == VEIL).filter_map(|f| f.source).collect();
        let veils = &mut b.content_mut().get_or_default::<Veils>().0;
        for veil in veils.iter_mut().filter(|v| holders.contains(&v.source)) {
            let effective = d.amount * d.multiplier;
            if effective <= 0. {
                break;
            }
            let take = effective.min(veil.pool);
            if take <= 0. {
                continue;
            }
            veil.pool -= take;
            if take >= effective - 1e-9 {
                d.cancel = true;
                break;
            }
            d.multiplier *= (effective - take) / effective;
        }
    });
}

/// Talent 2: allies in her range (the whole field in S3) gain max HP and element damage resistance,
/// held each frame. Several sources do not stack: the strongest counts.
fn ash(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let on = a.is_alive() && !a.is_hidden();
    let c = *a.unit_config::<Agoat>().unwrap();
    let scale = if a.active { c.ash_scale } else { 1. };
    let (hp, cut) = (c.ash_hp * scale, (c.ash_cut * scale).min(1.));
    let covered = b.aura_allies(i, ASH, on, |b, j| b.in_current_range(i, j));
    let last = b.actor_mut(i).content_mut().get_or_default::<AshScale>();
    let changed = last.scale.replace(scale).is_some_and(|x| (x - scale).abs() > 1e-12);
    // Snapshot before any withdrawals. Reuse the allocation even when summons join mid-wave.
    let mut targets = std::mem::take(&mut last.targets);
    targets.clear();
    targets.extend(b.ally_indices().map(|j| (j, covered.contains(&j))));
    if changed {
        b.lease_strongest(targets.iter().map(|t| t.0), ASH, i, 0., |_, _| false, |_, _| Value::Null);
    }
    for &(j, inside) in &targets {
        if !inside && b.actors()[j].buff(ASH).is_none() {
            continue;
        }
        b.lease_strongest([j], ASH, i, hp.abs() + cut.abs(), |_, _| inside, |_, _| json!({"hpPct": hp}));
    }
    b.actor_mut(i).content_mut().get_or_default::<AshScale>().targets = targets;
}

/// While S1 runs, each ally in her range gets an element heal 1 s after coming in, then every 1 s.
/// The clock is lost when the ally leaves. Auras of different sources count separately.
fn s1_aura(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let c = *a.unit_config::<Agoat>().unwrap();
    let on = a.is_alive() && !a.is_hidden() && a.active && c.recovery != 0. && a
        .unit_content()
        .and_then(|u| u.skill.as_ref())
        .is_some_and(|k| k.id == S1);
    let inside = b.aura_allies(i, S1_AURA, on, |b, j| b.in_current_range(i, j));
    let now = b.time();
    let due = b.pulse_targets(i, S1_AURA, now, &inside, Cadence::delayed(1.));
    for j in due {
        let amount = b.actors()[i].attack() * c.recovery;
        b.heal_element(j, amount, None);
    }
}

#[derive(Debug, Default)]
struct Injured(Vec<usize>);

fn check_injury(b: &mut Battle, i: usize, now: f64, speed: f64) -> f64 {
    const KEY: &str = "agoat2:linger";
    let a = &b.actors()[i];
    let inside = (a.is_alive() && !a.is_hidden()).then(|| {
        allies_in_grid(b, i)
    });
    let due = b.pulse_targets(i, KEY, now, inside.as_deref().unwrap_or_default(), Cadence::immediate(0.5));
    let mut injured = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Injured>().0);
    injured.retain(|&j| inside.as_ref().is_some_and(|pairs| pairs.contains(&j)));
    for j in due {
        let a = &b.actors()[j];
        if a.element_total() > 0. || a.flag(Flag::BurstLock) {
            if !injured.contains(&j) {
                injured.push(j);
            }
        } else {
            injured.retain(|&k| k != j);
        }
    }
    b.hold_stats(i, KEY, (!injured.is_empty()).then_some([(Attr::Aspd, speed)]));
    b.actor_mut(i).content_mut().get_or_default::<Injured>().0 = injured;
    b.next_pulse(i, KEY)
}

fn install_agoat(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Agoat>().unwrap();
    let h = b.hooks_mut();
    if c.shots > 0 {
        // During S3 the attack's heal scale applies to its element heal too.
        h.on_before_attack
            .on_owned(i, 0, false, |b, i, _, _, profile| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let actor = &b.actors()[i];
                if actor.active && actor.unit_config::<Agoat>().is_some_and(|c| c.shots > 0) {
                    profile.element_heal_ratio *= profile.heal_scale;
                }
            });
    }
    if c.mist > 0. {
        h.on_heal.modifier(i, 0, |b, i, j, _, opts| {
            let owner = b.hook_owner().unwrap();
            if i != Some(owner) {
                return;
            }
            let i = owner;
            let a = &b.actors()[i];
            let c = *a.unit_config::<Agoat>().unwrap();
            if opts.regen
                || a.content
                    .get::<Healing>()
                    .is_some_and(|h| h.applying_secondary)
            {
                return;
            }
            let atk = a.attack();
            let target = b.actor_mut(j);
            let mut buff = target
                .buffs()
                .iter()
                .find(|buff| buff.key == MIST)
                .cloned()
                .unwrap_or_else(|| {
                    let mut buff = Buff::new(MIST, Value::Null);
                    buff.source = Some(i);
                    buff.stacks = 0;
                    buff
                });
            let existing = buff.ticker;
            buff.left = c.mist_duration;
            buff.stacks = (buff.stacks + 1).min(c.mist_max);
            buff.ticker = Some(existing.map(|mut t| { t.data = atk; t }).unwrap_or_else(|| Cadence::delayed(1.).ticker(atk, mist_tick)));
            target.put(buff);
        });
    }
    b.hold_aura_on(i, Watch::ALLIES, move |b| ash(b, i));
    b.hooks_mut().on_tick.on_owned(i, 0, false, move |b, _| {
        s1_aura(b, i);
        veil_tick(b, i);
    });
    // Elemental damage its holder takes is scaled by 1 - ep_damage_resistance.
    b.hooks_mut()
        .on_element_hit
        .on_owned(i, 20, false, |b, j, d| {
            let i = b.hook_owner().unwrap();
            if !b.actors()[j].buffs().iter().any(|buff| buff.key == ASH && buff.source == Some(i)) {
                return;
            }
            let a = &b.actors()[i];
            let c = a.unit_config::<Agoat>().unwrap();
            let cut = (c.ash_cut * if a.active { c.ash_scale } else { 1. }).min(1.);
            if cut > 0. {
                d.multiplier *= (1. - cut).max(0.);
            }
        });
    if c.linger != 0. {
        b.hold_timed_aura(i, Watch::ALLIES, move |b, now| check_injury(b, i, now, c.linger));
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_spell.on(0, false, spell);
}
