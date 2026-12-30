use simcore_engine::engine::First;
use simcore_engine::engine::Schedule;
use simcore_engine::engine::{Beat, Cadence};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent, StatusEvent};

const S1: &str = "skchr_cello_1";
const S2: &str = "skchr_cello_2";
const S3: &str = "skchr_cello_3";
const APOPTOSIS: &str = "apoptosis";
const BURST: &str = "apoptosisBurst";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Cello {
    element_ratio: f64,
    song: f64,
    sluggish: f64,
    amp: f64,
    fragile: f64,
    elite: f64,
    dot: f64,
    dot_interval: f64,
    field_wide: bool,
    module_fragile: f64,
    tango_boost: f64,
    tango: [f64; 3],
}

#[derive(Debug, Default)]
struct Selection(Beat);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    u.mode_auras = &["cello:fragile"];
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    match skill.id.as_str() {
        S1 => {
            u.profile.no_attack_unless_skill = true;
            // S1 cannot target an enemy still recovering from an element burst.
            u.attack_condition = Some(|b, _, check| match check {
                AttackCheck::Target(j) => {
                    !b.actors()[j].flag(simcore_engine::engine::Flag::BurstLock)
                }
                _ => true,
            });
            skill.kind = SkillKind::Charges;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S2 => {
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
            skill.max_targets = Some(2);
        }
        S3 => {
            attack_bonus(skill, bb);
            skill.range = grid(&d["skill"]["rangeGrid"]);
            skill.attack.no_attack = true;
        }
        _ => return Err(format!("unknown Virtuosa skill {}", skill.id)),
    }
    u.install_owned_hooks = Some(install_owned);
    u.kit_config = Some(std::sync::Arc::new(Cello {
        element_ratio: n(bb, "ep_damage_ratio", 0.),
        song: n(t0, "ep_damage_ratio", 0.),
        sluggish: n(t0, "sluggish", 0.),
        amp: n(t1, "ep_damage_scale", 1.),
        fragile: n(t1, "damage_scale", 1.) - 1.,
        elite: n(&d["traitBb"], "ep_damage_scale", 1.),
        dot: n(t1, "damage_value", 0.),
        dot_interval: n(t1, "interval", 1.).max(0.1),
        field_wide: !t1["damage_value"].is_null(),
        module_fragile: n(&d["moduleTalents"], "damage_scale", 1.) - 1.,
        tango_boost: n(bb, "scale_delta_to_one", 1.),
        tango: ["max_hp", "atk", "def"].map(|key| n(bb, &format!("cello_s_3[{key}].{key}"), 0.)),
    }));
    Ok(())
}

fn live(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

fn has_burst(b: &Battle, j: usize) -> bool {
    b.actors()[j].buffs.iter().any(|f| f.key == BURST)
}

fn boost(b: &Battle, i: usize, c: &Cello) -> f64 {
    if b.actors()[i].active && b.actors()[i].skill_definition().is_some_and(|s| s.id == S3) {
        c.tango_boost
    } else {
        1.
    }
}

fn element_dmg(b: &mut Battle, i: usize, j: usize, amount: f64, tag: &'static str) {
    if amount > 0. && b.actors()[j].alive && b.actors()[j].hp() > 0. {
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Element, amount,
            DamagePath::NotApplicable,
            AttackType::None,
        );
        hit.element = Some(APOPTOSIS);
        hit.tags = vec![tag];
        b.deal_damage(j, hit);
    }
}

fn other_operators(b: &Battle, i: usize) -> impl Iterator<Item = usize> + '_ {
    crate::professions::allies_in_grid(b, i)
        .into_iter()
        .filter(move |&j| j != i && b.actors()[j].is_operator())
}

fn top(ops: impl Iterator<Item = usize>, stat: impl Fn(usize) -> f64) -> Option<usize> {
    ops.reduce(|best, j| if stat(j) > stat(best) + 1e-9 { j } else { best })
}

fn pick_partner(b: &mut Battle, i: usize) {
    let partner = top(other_operators(b, i), |j| b.actors()[j].attack());
    let targets = [Some(i), partner];
    first_aura(b, i, "cello:attack", &targets.into_iter().flatten().collect::<Vec<_>>());
}

/// The ally with the highest current maximum HP, ATK and DEF in range each have that stat raised while S3 is on.
fn hold_tango(b: &mut Battle, i: usize, enabled: bool) {
    let a = &b.actors()[i];
    let on = enabled && live(b, i) && a.active && a.skill_definition().is_some_and(|s| s.id == S3);
    let values = a.unit_config::<Cello>().unwrap().tango;
    let grants = [
        ("cello:tango:hp", "hpPct"),
        ("cello:tango:atk", "atkPct"),
        ("cello:tango:def", "defPct"),
    ];
    for ((key, attr), amount) in grants.into_iter().zip(values) {
        b.lease_on(&[], key, i, amount, || json!({(attr): amount}));
    }
    if !on {
        return;
    }
    let tops = [
        top(other_operators(b, i), |j| b.actors()[j].max_hp()),
        top(other_operators(b, i), |j| b.actors()[j].attack()),
        top(other_operators(b, i), |j| b.actors()[j].defense()),
    ];
    for (((key, attr), amount), target) in grants
        .into_iter()
        .zip(values)
        .zip(tops)
    {
        b.lease_on(target.as_slice(), key, i, amount, || json!({(attr): amount}));
    }
}

/// 元素脆弱 on every enemy in range (the module), or on those in 元素爆发 (the talent, stronger during S3): one status,
/// so an enemy both reach has the stronger.
fn hold_fragile(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Cello>().unwrap();
    let (module, talent) = (c.module_fragile, c.fragile * boost(b, i, c));
    let on = live(b, i);
    let foes = b.aura_foes(i, "cello:fragile", on, |e| !e.is_target_free());
    let all = 0..b.actors().len();
    b.lease_status_by(all, Status::ElementalFragile.key(), i, |b, j| {
        let mut value = 0.;
        if foes.contains(&j) {
            value = f64::max(module, if has_burst(b, j) { talent } else { 0. });
        }
        (value > 0.).then(|| {
            let mut status = StatusEvent::new(Status::ElementalFragile, f64::INFINITY);
            status.value = Some(value);
            status
        })
    });
}

fn install_mind_reconstruction(b: &mut Battle, i: usize, amp: f64) {
    if amp <= 1. {
        return;
    }
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        let c = b.actors()[i].unit_config::<Cello>().unwrap();
        let on = live(b, i);
        let global = c.field_wide;
        let foes = b.aura_members(i, "cello:mind", |b, j| {
            let a = &b.actors()[j];
            on && a.is_alive() && a.is_enemy() && !a.is_hidden() && (global || b.body_in_current_range(i, j))
        }, |_, _| true);
        first_aura(b, i, "cello:mind", &foes);
    });
    b.hooks_mut().on_element_hit.on_owned(i, 0, false, |b, j, hit| {
        if hit.kind == DamageType::Element && hit.element == Some(APOPTOSIS)
            && let Some(i) = b.hook_owner()
            && b.actors()[j].buff("cello:mind").is_some_and(|f| f.source == Some(i))
            && live(b, i)
        {
            let c = b.actors()[i].unit_config::<Cello>().unwrap();
            hit.multiplier *= 1. + (c.amp - 1.) * boost(b, i, c);
        }
    });
}

/// The third module's damage on `enemy`, from `source`.
#[derive(Clone, Copy, Debug)]
struct Decay {
    enemy: usize,
    source: usize,
    amount: f64,
    next: Schedule,
}

#[derive(Debug, Default)]
struct Decays {
    running: Vec<Decay>,
    /// (塑心, enemy) of the current bursts she has already met.
    met: Vec<(usize, usize)>,
    /// The 塑心 in the mode of their S2 or S3.
    switched: Vec<usize>,
}

/// One frame of the third module's damage. It starts on an enemy as its apoptosis burst starts (or as she
/// arrives in one): an enemy has one whoever gave it, with its value (S3 included) fixed then, a hit at once and
/// one every `interval` until the burst or its 塑心 is gone.
fn decay(b: &mut Battle, now: f64, slots: &[usize]) {
    let sources: Vec<usize> = slots
        .iter()
        .copied()
        .filter(|&i| live(b, i) && b.actors()[i].unit_config::<Cello>().unwrap().dot > 0.)
        .collect();
    if sources.is_empty() && b.content().get::<Decays>().is_none() {
        return;
    }
    let bursting: Vec<usize> =
        (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy() && live(b, j) && has_burst(b, j)).collect();
    let mut state = std::mem::take(b.content_mut().get_or_default::<Decays>());
    state.running.retain(|d| sources.contains(&d.source) && bursting.contains(&d.enemy));
    state.met.retain(|(i, j)| sources.contains(i) && bursting.contains(j));
    for &i in &sources {
        let a = &b.actors()[i];
        let on = a.active && a.skill_definition().is_some_and(|s| s.id == S2 || s.id == S3);
        if on != state.switched.contains(&i) {
            state.running.retain(|d| d.source != i);
            state.met.retain(|m| m.0 != i);
            if on {
                state.switched.push(i);
            } else {
                state.switched.retain(|&k| k != i);
            }
        }
    }
    let mut due = Vec::new();
    for &j in &bursting {
        for &i in &sources {
            if state.met.contains(&(i, j)) {
                continue;
            }
            state.met.push((i, j));
            if !state.running.iter().any(|d| d.enemy == j) {
                let c = b.actors()[i].unit_config::<Cello>().unwrap();
                state.running.push(Decay { enemy: j, source: i, amount: c.dot * boost(b, i, c), next: Cadence::immediate(c.dot_interval).starting(now) });
            }
        }
    }
    for d in &mut state.running {
        if d.next.due(now) {
            due.push((d.enemy, d.source, d.amount));
        }
    }
    *b.content_mut().get_or_default::<Decays>() = state;
    for (j, source, amount) in due {
        let mut hit = DamageEvent::classified_sourceless(
            DamageType::Elemental, amount, None, Some(source),
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.element = Some(APOPTOSIS);
        hit.can_dodge = false;
        hit.tags = vec!["talent", "elementDmg"];
        b.deal_damage(j, hit);
    }
}

pub(super) fn install(h: &mut Hooks) {
    on_kit_tick::<Cello>(h, decay);
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Cello>().unwrap();
    let (amp, elite) = (c.amp, c.elite);
    let skill = b.actors()[i].skill_definition().map(|s| s.id.as_str());
    let (s1, s2) = (skill == Some(S1), skill == Some(S2));
    let (song, sluggish, fragile, module_fragile) =
        (c.song, c.sluggish, c.fragile, c.module_fragile);
    b.schedule_periodic(Cadence::new(1., First::After(0.9)), Some(i), move |b| {
        if live(b, i) {
            for j in b.range_targets_in_index_order(i, false) {
                let amount = b.actors()[i].attack() * song;
                element_dmg(b, i, j, amount, "talent");
                if sluggish > 0. && b.actors()[j].alive {
                    b.status(i, j, Status::Sluggish, sluggish);
                }
            }
        }
        true
    });
    install_mind_reconstruction(b, i, amp);
    if elite > 1. {
        b.hooks_mut()
            .on_element_hit
            .on_owned(i, 0, false, |b, j, hit| {
                let owner = b.hook_owner().unwrap();
                if hit.source == Some(owner)
                    && hit.kind == DamageType::Element
                    && b.actors()[j].is_enemy()
                    && b.actors()[j].elite_or_boss()
                {
                    hit.multiplier *= b.actors()[owner].unit_config::<Cello>().unwrap().elite;
                }
            });
    }
    if fragile > 0. || module_fragile > 0. {
        b.hold_aura_on(i, Watch::ANYONE, move |b| hold_fragile(b, i));
    }
    let h = b.hooks_mut();
    if s1 {
        h.on_attack_hit
            .on_owned(i, 0, false, |b, owner, j, impact| {
                if b.hook_owner() == Some(owner) && impact.is_skill() {
                    let a = &b.actors()[owner];
                    let c = a.unit_config::<Cello>().unwrap();
                    element_dmg(b, owner, j, a.attack() * c.element_ratio, "skill");
                }
            });
    }
    if s2 {
        h.on_damage_hit.on_owned(i, -1000, false, |b, j, hit| {
            let Some(source) = hit.source else { return };
            let owner = b.hook_owner().unwrap();
            let a = &b.actors()[owner];
            if a.active
                && live(b, owner)
                && b.actors()[source].buff("cello:attack").is_some_and(|f| f.source == Some(owner))
                && b.actors()[j].is_enemy()
                && !hit.cancel
                && hit.amount > 0.
                && !matches!(hit.kind, DamageType::Element | DamageType::Elemental)
            {
                let c = a.unit_config::<Cello>().unwrap();
                element_dmg(b, owner, j, a.attack() * c.element_ratio, "skill");
            }
        });
    }
    if !s1 {
        h.on_skill_tick.for_unit(i, |b, i, s| {
            let dt = b.dt();
            let selection = b.actor_mut(i).content_mut().get_or_default::<Selection>();
            if selection.0.at_frame_start(dt, Cadence::immediate(0.3)) {
                match s.id.as_str() {
                    S2 => pick_partner(b, i),
                    S3 => hold_tango(b, i, true),
                    _ => {}
                }
            }
        });
        h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
            if b.hook_owner() != Some(i) { return; }
            b.actor_mut(i).content_mut().get_or_default::<Selection>().0.reset();
            if b.actors()[i].skill_definition().is_some_and(|s| s.id == S3) {
                hold_tango(b, i, false);
            } else {
                first_aura(b, i, "cello:attack", &[]);
            }
        });
    }
}
