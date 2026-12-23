use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, StatusEvent};
use std::rc::Rc;

const S1: &str = "skchr_cello_1";
const S2: &str = "skchr_cello_2";
const S3: &str = "skchr_cello_3";
const APOPTOSIS: &str = "apoptosis";
const BURST: &str = "apoptosisBurst";
const PARTNER_PERIOD: f64 = 0.5;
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
struct Memory {
    partner: Option<usize>,
    pick: f64,
    tango: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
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
    u.kit_config = Some(Rc::new(Cello {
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
        let mut hit = DamageEvent::new(Some(i), DamageType::Element, amount);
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
    let m = b.actor_mut(i).content_mut().get_or_default::<Memory>();
    m.pick = PARTNER_PERIOD;
    m.partner = partner;
}

fn tango_tick(b: &mut Battle, i: usize) {
    let mem = b.actor_mut(i).content_mut().get_or_default::<Memory>();
    mem.tango += DT;
    if mem.tango < 0.5 {
        return;
    }
    mem.tango = 0.;
    let Some(c) = b.actors()[i].unit_config::<Cello>() else {
        return;
    };
    let values = c.tango;
    let tops = [
        top(other_operators(b, i), |j| b.actors()[j].base_hp()),
        top(other_operators(b, i), |j| {
            b.actors()[j].unit_content().map_or(0., |u| u.stats.atk)
        }),
        top(other_operators(b, i), |j| b.actors()[j].base_defenses().0),
    ];
    for (((key, attr), amount), target) in [
        ("cello:tango:hp", "hpPct"),
        ("cello:tango:atk", "atkPct"),
        ("cello:tango:def", "defPct"),
    ]
    .into_iter()
    .zip(values)
    .zip(tops)
    {
        if let Some(j) = target {
            let mut f = Buff::new(key, json!({(attr): amount}));
            f.left = 0.75;
            f.source = Some(i);
            b.actor_mut(j).put(f);
        }
    }
}

fn fragile_aura(b: &mut Battle, i: usize, fragile: f64, only_burst: bool) {
    for j in b.range_targets_in_index_order(i, false) {
        if !only_burst || has_burst(b, j) {
            let mut status = StatusEvent::new(Status::ElementalFragile, 0.4);
            status.value = Some(fragile);
            b.apply_status(Some(i), j, status);
        }
    }
}

#[derive(Debug, Default)]
struct MindReconstruction(Vec<usize>);

fn install_mind_reconstruction(b: &mut Battle, i: usize, amp: f64) {
    if b.content().get::<MindReconstruction>().is_none() {
        b.hooks_mut().on_element_hit.on(0, false, |b, j, hit| {
            if hit.kind != DamageType::Element
                || hit.element != Some(APOPTOSIS)
                || !b.actors()[j].is_enemy()
            {
                return;
            }
            let mut best = 1.0_f64;
            for &i in &b.content().get::<MindReconstruction>().unwrap().0 {
                let c = b.actors()[i].unit_config::<Cello>().unwrap();
                if live(b, i) && (c.field_wide || b.body_in_current_range(i, j)) {
                    best = best.max(1. + (c.amp - 1.) * boost(b, i, c));
                }
            }
            hit.multiplier *= best;
        });
    }
    let sources = &mut b.content_mut().get_or_default::<MindReconstruction>().0;
    if amp > 1. {
        sources.push(i);
    }
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Cello>().unwrap();
    let (amp, elite) = (c.amp, c.elite);
    let skill = b.actors()[i].skill_definition().map(|s| s.id.as_str());
    let (s1, s2) = (skill == Some(S1), skill == Some(S2));
    let (song, sluggish, fragile, module_fragile, dot, interval) = (
        c.song,
        c.sluggish,
        c.fragile,
        c.module_fragile,
        c.dot,
        c.dot_interval,
    );
    b.every_owned_effect(i, 1., false, move |b| {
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
    if fragile > 0. {
        b.every_owned_effect(i, 0.25, false, move |b| {
            if live(b, i)
                && let Some(c) = b.actors()[i].unit_config::<Cello>()
            {
                fragile_aura(b, i, fragile * boost(b, i, c), true);
            }
            true
        });
    }
    if dot > 0. {
        b.every_owned_effect(i, interval, false, move |b| {
            if live(b, i)
                && let Some(c) = b.actors()[i].unit_config::<Cello>()
            {
                let amount = dot * boost(b, i, c);
                for j in 0.. {
                    if j >= b.actors().len() {
                        break;
                    }
                    if b.actors()[j].is_enemy() && live(b, j) && has_burst(b, j) {
                        let mut hit = DamageEvent::new(Some(i), DamageType::Elemental, amount);
                        hit.element = Some(APOPTOSIS);
                        hit.can_dodge = false;
                        hit.tags = vec!["talent", "elementDmg"];
                        b.deal_damage(j, hit);
                    }
                }
            }
            true
        });
    }
    if module_fragile > 0. {
        b.every_owned_effect(i, 0.25, false, move |b| {
            if live(b, i) {
                fragile_aura(b, i, module_fragile, false);
            }
            true
        });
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
                && (source == owner
                    || a.content.get::<Memory>().and_then(|m| m.partner) == Some(source))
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
    h.on_skill_open.on_owned(i, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        match s.id.as_str() {
            S2 => pick_partner(b, i),
            S3 => {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Memory>()
                    .tango = f64::INFINITY
            }
            _ => {}
        }
    });
    h.on_skill_tick.on_owned(i, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        match s.id.as_str() {
            S2 => {
                let m = b.actor_mut(i).content_mut().get_or_default::<Memory>();
                m.pick -= DT;
                if m.pick <= 0. || !m.partner.is_some_and(|j| live(b, j)) {
                    pick_partner(b, i);
                }
            }
            S3 => tango_tick(b, i),
            _ => {}
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i)
            && let Some(m) = b.actor_mut(i).content_mut().get_mut::<Memory>()
        {
            m.partner = None;
        }
    });
}
