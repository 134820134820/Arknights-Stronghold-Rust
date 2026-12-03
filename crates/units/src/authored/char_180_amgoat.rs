use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, AttackType, Battle, Buff, DamageEvent, hooks::Hooks};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::rc::Rc;

const S1: &str = "skchr_amgoat_1";
const S2: &str = "skchr_amgoat_2";
const S3: &str = "skchr_amgoat_3";
const AURA: &str = "talent:amgoat:casters";
const DUET: &str = "skill:amgoat:duet";
const IGNITE: &str = "amgoat:ignite";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Debug)]
struct Amgoat {
    skill: &'static str,
    aura: f64,
    carried: bool,
    sp: (f64, f64),
    aspd: (f64, f64),
    elite_max: bool,
    elite_sp: f64,
    duet_first: f64,
    duet_later: f64,
    duet_atk: f64,
    ignite_cut: f64,
    ignite_time: f64,
    ignite_first: f64,
    ignite_last: f64,
    lava_targets: usize,
    grid: Range,
}

#[derive(Debug, Default)]
struct DuetCasts(u32);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let skill_def = &d["skill"];
    let bb = &skill_def["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let v = |key, default| n(bb, key, default);
    let pen = n(tb, "magic_resist_penetrate_fixed", 0.);
    let aura = n(t0, "atk", 0.);
    let ignite_first = v("atk_scale", 1.);
    unit.kit_config = Some(Rc::new(Amgoat {
        skill: *SKILLS.iter().find(|&&id| id == skill.id).unwrap(),
        aura,
        // CCR-X's carried version starts at module stage 2, where the season blackboard raises this bonus.
        carried: pen > 0. && aura > 0.16,
        sp: (n(t1, "sp_min", 0.), n(t1, "sp_max", 0.)),
        aspd: (n(t1, "attack_speed_min", 0.), n(t1, "attack_speed_max", 0.)),
        elite_max: n(t1, "factor", 0.) > 0.,
        elite_sp: n(tb, "sp", 0.),
        duet_first: v("amgoat_s_1[a].attack_speed", 0.),
        duet_later: v("amgoat_s_1[b].attack_speed", 0.),
        duet_atk: v("amgoat_s_1[b].atk", 0.),
        ignite_cut: v("magic_resistance", 0.),
        ignite_time: v("duration", 0.),
        ignite_first,
        ignite_last: v("atk_scale_2", ignite_first),
        lava_targets: v("attack@max_target", 1.).max(1.) as usize,
        grid: unit.range.clone(),
    }));
    if pen > 0. {
        unit.talents.push(Talent::Permanent {
            key: "trait:amgoat:resIgnore".into(),
            mods: vec![("resIgnoreFlat".into(), pen)],
        });
    }
    if skill.id == S2 {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(ignite_first);
    }
    if skill.id == S3 {
        skill.range = grid(&skill_def["rangeGrid"]).or_else(|| {
            Some(
                (-3_i32..=3)
                    .rev()
                    .flat_map(|r| {
                        let width = 3 - r.abs();
                        (-width..=width).map(move |c| [r, c])
                    })
                    .collect(),
            )
        });
        skill.attack.all_in_range = true;
        push_mod(&mut skill.mods, "atkPct", v("atk", 0.));
        bat_layered(
            &d["skill"],
            &mut skill.mods,
            bat_mod(v("base_attack_time", 0.), unit.stats.bat, false),
        );
    }
    Ok(())
}

fn elite(a: &Actor) -> bool {
    a.enemy_definition()
        .is_some_and(|e| matches!(e.rank.as_str(), "BOSS" | "ELITE"))
}

fn deploy(b: &mut Battle, i: usize) {
    let Some(c) = b.actors()[i].unit_config::<Amgoat>().cloned() else {
        return;
    };
    b.actor_mut(i).content_mut().get_or_default::<DuetCasts>().0 = 0;
    let top = c.elite_max
        && b.actors().iter().enumerate().any(|(j, a)| {
            elite(a) && a.is_area_target() && !a.stealthed() && b.inside_range(i, j, &c.grid)
        });
    let mut draw = |(lo, hi): (f64, f64)| {
        if hi <= lo {
            0.
        } else if top {
            hi.ceil() - 1.
        } else {
            (lo + b.rng_draw() * (hi - lo)).floor()
        }
    };
    let sp = draw(c.sp);
    let aspd = draw(c.aspd);
    b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
    if aspd > 0. {
        b.actor_mut(i)
            .put(Buff::new("talent:amgoat:wildfire", json!({"aspd":aspd})));
    }
}

fn aura(b: &mut Battle, i: usize) -> bool {
    let source = &b.actors()[i];
    let c = source.unit_config::<Amgoat>().unwrap();
    let value = c.aura;
    if !(c.carried || source.alive) {
        return true;
    }
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.alive || a.is_enemy() || a.is_device() {
            continue;
        }
        // alliesFor reads every other ally's stats before installAura selects Casters.
        if (i != j && a.is_isolated()) || !a.is_operator() || a.profession() != Some("CASTER") {
            continue;
        }
        let stronger = a.buffs.iter().any(|buff| {
            buff.key == AURA
                && buff.left > 0.05
                && buff.source.is_some_and(|other| {
                    other != i
                        && b.actors()[other]
                            .unit_config::<Amgoat>()
                            .is_some_and(|c| c.aura > value)
                })
        });
        if !stronger {
            let mut buff = Buff::new(AURA, json!({"atkPct":value}));
            buff.left = 0.6;
            buff.source = Some(i);
            b.actor_mut(j).put(buff);
        }
    }
    true
}

fn cut(b: &mut Battle, source: usize, target: usize) {
    let c = b.actors()[source].unit_config::<Amgoat>().unwrap();
    if c.ignite_cut != 0. {
        b.apply_strongest(
            target,
            IGNITE,
            c.ignite_time,
            c.ignite_cut,
            json!({"resMul":(1. + c.ignite_cut).max(0.)}),
            Some(source),
        );
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Amgoat>()
            .is_some_and(|c| c.skill == S3)
        {
            b.hooks_mut()
                .on_before_attack
                .on_owned(i, 0, false, |b, i, targets, _, _| {
                    if b.hook_owner() != Some(i) {
                        return;
                    }
                    let Some(c) = b.actors()[i].unit_config::<Amgoat>() else {
                        return;
                    };
                    let limit = c.lava_targets;
                    if !b.actors()[i].active || targets.len() <= limit {
                        return;
                    }
                    for j in (1..targets.len()).rev() {
                        targets.swap(j, (b.rng_draw() * (j + 1) as f64).floor() as usize);
                    }
                    targets.truncate(limit);
                });
        }
        if b.actors()[i]
            .unit_config::<Amgoat>()
            .is_some_and(|c| c.aura > 0.)
        {
            b.every_owned_effect(i, 0.5, true, move |b| aura(b, i));
        }
    });
    h.on_deploy.on(0, false, |b, i, _| deploy(b, i));
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id != S1 {
            return;
        }
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Amgoat>().cloned() else {
            return;
        };
        let casts = a.content_mut().get_or_default::<DuetCasts>();
        casts.0 += 1;
        let mods = if casts.0 == 1 {
            json!({"aspd":c.duet_first})
        } else {
            json!({"aspd":c.duet_later,"atkPct":c.duet_atk})
        };
        a.put(Buff::new(DUET, mods));
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Amgoat>().is_some() {
            b.actor_mut(i).remove(DUET);
        }
    });
    h.on_damage_hit.on(50, false, |b, t, d| {
        if b.actors()[t].is_enemy()
            && d.is_attack
            && d.is_skill
            && d.attack_type != AttackType::Splash
            && !d.tags.contains(&IGNITE)
        {
            if let Some(i) = d.source.filter(|&i| {
                b.actors()[i]
                    .unit_config::<Amgoat>()
                    .is_some_and(|c| c.skill == S2)
            }) {
                cut(b, i, t);
            }
        }
    });
    h.on_damage_taken.on(0, false, |b, t, d, _| {
        if d.is_attack
            && d.attack_type != AttackType::Splash
            && !d.tags.contains(&IGNITE)
            && elite(&b.actors()[t])
        {
            if let Some(i) = d.source {
                if let Some(sp) = b.actors()[i].unit_config::<Amgoat>().map(|c| c.elite_sp) {
                    b.gain_skill_points(i, sp, SpSource::Trait, SpGainOptions::default());
                }
            }
        }
    });
    h.on_attack_hit.on(0, false, |b, i, t, impact| {
        let a = &b.actors()[i];
        if !impact.is_skill() {
            return;
        }
        let Some(c) = a.unit_config::<Amgoat>().filter(|c| c.skill == S2) else {
            return;
        };
        let (splash, last) = (a.s.atk * c.ignite_first, a.s.atk * c.ignite_last);
        let (x, y) = b.actors()[t].position();
        let damage = |amount, splash| {
            let mut d = DamageEvent::new(Some(i), DamageType::Arts, amount);
            d.is_attack = true;
            d.is_skill = true;
            if splash {
                d.attack_type = AttackType::Splash;
            }
            d.tags.push(IGNITE);
            d
        };
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            let (dx, dy) = (a.x - x, a.y - y);
            if j != t
                && a.is_area_target()
                && !a.stealthed()
                && dx * dx + dy * dy <= 2.25 + 1e-9
            {
                b.deal_damage(j, damage(splash, true));
                cut(b, i, j);
            }
        }
        if b.actors()[t].alive && b.actors()[t].hp() > 0. {
            b.deal_damage(t, damage(last, false));
        }
    });
}
