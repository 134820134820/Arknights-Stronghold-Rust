use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, BuffTicker, CLIP_FRAME, DamageEvent, SpGainOptions, SpSource};
use simcore_model::math::hypot;

const S1: &str = "skchr_ifrit_1";
const S2: &str = "skchr_ifrit_2";
const S3: &str = "skchr_ifrit_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// The talent, S2 and S3 each stack once per 伊芙利特
const MELT: &str = "ifrit:meltdown";
const PYRO_DEF: &str = "ifrit:pyroDef";
const PYRO_BURN: &str = "ifrit:pyroBurn";
const SCORCH_RES: &str = "ifrit:scorchRes";
const SCORCH: &str = "ifrit:scorch";

#[derive(Clone, Copy, Debug)]
struct Ifrit {
    melt: f64,
    sp: f64,
    sp_interval: f64,
    dice_sp: f64,
    dice_interval: f64,
    dice_prob: f64,
    min_distance: f64,
    max_distance: f64,
    distance_scale: f64,
    burn_gauge: f64,
    burst_damage: f64,
    pyro_def: f64,
    pyro_duration: f64,
    pyro_scale: f64,
    scorch_scale: f64,
    scorch_res: f64,
    hp_ratio: f64,
}

#[derive(Debug, Default)]
struct Rhine {
    sp: f64,
    dice: f64,
}

#[derive(Debug, Default)]
struct Scorch {
    elapsed: f64,
    next: f64,
    losses: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match skill.id.as_str() {
        S1 => {
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        S2 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S3 => {
            skill.attack.enabled = true;
            skill.attack.no_attack = true;
        }
        _ => unreachable!("registered Ifrit skill"),
    }
    let t1 = &d["namedTalents"][1]["bb"];
    let tr = &d["traitBb"];
    let interval = n(t1, "interval", 6.).max(CLIP_FRAME / 8.);
    unit.kit_config = Some(std::sync::Arc::new(Ifrit {
        melt: n(&d["namedTalents"][0]["bb"], "magic_resistance", 0.),
        sp: n(t1, "sp", 0.),
        sp_interval: interval,
        dice_sp: n(t1, "ifrit_e_002[dice_sp].sp", 0.),
        dice_interval: n(t1, "ifrit_e_002[dice_sp].interval", interval).max(CLIP_FRAME / 8.),
        dice_prob: n(t1, "ifrit_e_002[dice_sp].prob", 0.),
        min_distance: n(tr, "min_dist", 0.),
        max_distance: n(tr, "max_dist", 4.),
        distance_scale: if tr["max_dist"].is_null() {
            0.
        } else {
            n(tr, "damage_scale", 0.)
        },
        burn_gauge: n(tr, "ep_damage_ratio", 0.),
        burst_damage: n(&d["moduleTalents"], "element_atk_scale", 0.),
        pyro_def: n(bb, "def", 0.),
        pyro_duration: n(bb, "duration", 3.),
        pyro_scale: n(bb, "burn.atk_scale", 0.),
        scorch_scale: n(bb, "atk_scale", 0.),
        scorch_res: n(bb, "magic_resistance", 0.),
        hp_ratio: n(bb, "hp_ratio", 0.),
    }));
    Ok(())
}

fn res_cut(value: f64) -> Value {
    if value.abs() < 1. {
        json!({"resMul": (1. + value).max(0.)})
    } else {
        json!({"resFlat": value})
    }
}

fn pyro_burn(b: &mut Battle, target: usize, buff: &Buff) {
    if let (Some(source), Some(ticker)) = (buff.source, buff.ticker) {
        // pyroclasm reads live ATK even after Ifrit leaves the field.
        let mut hit = DamageEvent::from_tags(
            Some(source),
            DamageType::Arts,
            b.actors()[source].attack() * ticker.data,
            vec!["dot", "skill", "ifrit:burn"],
        );
        hit.is_skill = true;
        hit.can_dodge = false;
        b.deal_damage(target, hit);
    }
}

fn pyroclasm(b: &mut Battle, i: usize, target: usize, c: Ifrit) {
    if !b.actors()[target].alive || !b.actors()[target].is_enemy() {
        return;
    }
    if c.pyro_def != 0. {
        b.apply_strongest(
            target,
            &format!("{PYRO_DEF}:{}", i + 1),
            c.pyro_duration,
            c.pyro_def,
            json!({"defFlat": c.pyro_def}),
            Some(i),
        );
    }
    if c.pyro_scale > 0. {
        let mut burn = Buff::new(&format!("{PYRO_BURN}:{}", i + 1), Value::Null);
        burn.left = c.pyro_duration;
        burn.source = Some(i);
        burn.ticker = Some(BuffTicker {
            interval: 1.,
            acc: 0.,
            data: c.pyro_scale,
            tick: pyro_burn,
        });
        b.actor_mut(target).put(burn);
    }
}

fn scorch(b: &mut Battle, i: usize, c: Ifrit) {
    for target in b.range_targets_in_index_order(i, true) {
        if c.scorch_res != 0. {
            // The RES cut also affects the tick that applies it.
            b.apply_strongest(
                target,
                &format!("{SCORCH_RES}:{}", i + 1),
                1.,
                c.scorch_res,
                res_cut(c.scorch_res),
                Some(i),
            );
        }
        if b.actors()[target].alive && c.scorch_scale > 0. {
            let mut hit = DamageEvent::new(
                Some(i),
                DamageType::Arts,
                b.actors()[i].attack() * c.scorch_scale,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", SCORCH];
            b.deal_damage(target, hit);
        }
    }
}

fn tick_scorch(b: &mut Battle, i: usize, c: Ifrit) {
    let dt = b.dt();
    // S3 ends when she cannot act. The check reads her stats, which also syncs her HP to its maximum.
    if !b.actors()[i].can_act() {
        b.end_skill(i);
        return;
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Scorch>();
    state.elapsed += dt;
    let elapsed = state.elapsed;
    // S3 strikes once a second and loses HP once a second, both longer than a frame.
    let pulse = elapsed >= state.next - 1e-6;
    if pulse {
        state.next += 1.;
    }
    if pulse {
        scorch(b, i, c);
    }
    let a = b.actor_mut(i);
    let max_hp = a.max_hp();
    let alive = a.alive;
    let state = a.content_mut().get_or_default::<Scorch>();
    if alive && c.hp_ratio > 0. && elapsed >= f64::from(state.losses + 1) - 1e-6 {
        state.losses += 1;
        b.apply_skipped_loss(i, max_hp * c.hp_ratio, Some(i), &["skill", SCORCH]);
    }
}

fn tick_rhine(b: &mut Battle, i: usize, c: Ifrit) {
    let dt = b.dt();
    if !b.actors()[i].alive {
        return;
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Rhine>();
    state.sp += dt;
    state.dice += dt;
    let mut sp = state.sp;
    let mut dice = state.dice;
    for _ in 0..8 {
        if !(c.sp > 0. && sp >= c.sp_interval - 1e-6) {
            break;
        }
        sp -= c.sp_interval;
        b.gain_skill_points(i, c.sp, SpSource::Talent, SpGainOptions::default());
    }
    for _ in 0..8 {
        if !(c.dice_sp > 0. && c.dice_prob > 0. && dice >= c.dice_interval - 1e-6) {
            break;
        }
        dice -= c.dice_interval;
        if b.rng_draw() < c.dice_prob {
            b.gain_skill_points(i, c.dice_sp, SpSource::Talent, SpGainOptions::default());
        }
    }
    *b.actor_mut(i).content_mut().get_or_default::<Rhine>() = Rhine { sp, dice };
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Ifrit>()
            .copied()
            .filter(|c| c.melt != 0.)
        {
            let melt = format!("{MELT}:{}", i + 1);
            b.hold_aura_on(i, Watch::ANYONE, move |b| {
                let up = b.actors()[i].alive;
                let all = 0..b.actors().len();
                b.lease_strongest(
                    all,
                    &melt,
                    i,
                    c.melt,
                    |b, j| {
                        let e = &b.actors()[j];
                        up && e.is_enemy()
                            && e.alive
                            && !e.hidden
                            && b.body_in_current_range(i, j)
                    },
                    |_, _| res_cut(c.melt),
                );
            });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Ifrit>().is_some() {
            *b.actor_mut(i).content_mut().get_or_default::<Rhine>() = Rhine::default();
        }
    });
    on_kit_tick::<Ifrit>(h, |b, _, slots| {
        for &i in slots {
            if let Some(c) = b.actors()[i].unit_config::<Ifrit>().copied() {
                tick_rhine(b, i, c);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == S3 && b.actors()[i].unit_config::<Ifrit>().is_some() {
            // The opening clip is shorter when she faces up or down.
            let next = if matches!(b.actors()[i].dir.as_str(), "UP" | "DOWN") {
                10. / 30.
            } else {
                0.4
            };
            *b.actor_mut(i).content_mut().get_or_default::<Scorch>() = Scorch {
                next,
                ..Default::default()
            };
        }
    });
    h.on_skill_tick.on_kit::<Ifrit>(|b, i, k| {
        if k.id == S3
            && let Some(c) = b.actors()[i].unit_config::<Ifrit>().copied()
        {
            tick_scorch(b, i, c);
        }
    });
    h.on_attack_hit.on(0, false, |b, i, target, impact| {
        if impact.is_skill()
            && b.actors()[i].skill_definition().is_some_and(|k| k.id == S2)
            && let Some(c) = b.actors()[i].unit_config::<Ifrit>().copied()
        {
            pyroclasm(b, i, target, c);
        }
    });
    h.on_damage_hit.on(0, false, |b, target, hit| {
        let Some(i) = hit.source else {
            return;
        };
        let a = &b.actors()[i];
        let e = &b.actors()[target];
        if hit.kind == DamageType::Element || !a.alive || !e.is_enemy() {
            return;
        }
        if let Some(c) = a.unit_config::<Ifrit>().filter(|c| c.distance_scale > 0.) {
            let (x, y) = a.position();
            let (tx, ty) = e.position();
            let distance = hypot(tx - x, ty - y);
            let ratio = if c.max_distance > c.min_distance {
                ((distance - c.min_distance) / (c.max_distance - c.min_distance)).clamp(0., 1.)
            } else {
                1.
            };
            hit.multiplier *= 1. + c.distance_scale * ratio;
        }
    });
    h.on_damage_applied
        .on(0, false, |b, target, hit, amount, _| {
            let Some(i) = hit.source else {
                return;
            };
            let a = &b.actors()[i];
            let e = &b.actors()[target];
            let Some(c) = a
                .unit_config::<Ifrit>()
                .copied()
                .filter(|_| e.is_enemy() && e.hp() > 0.)
            else {
                return;
            };
            if c.burst_damage > 0.
                && (hit.is_attack || hit.tags.contains(&SCORCH))
                && e.in_burn_burst()
            {
                let mut damage = DamageEvent::from_tags(
                    Some(i),
                    DamageType::Elemental,
                    a.attack() * c.burst_damage,
                    vec!["dot", "module", MELT],
                );
                damage.element = Some("burn");
                damage.can_dodge = false;
                b.deal_damage(target, damage);
            }
            if c.burn_gauge > 0.
                && hit.kind == DamageType::Arts
                && amount > 0.
                && b.actors()[i].alive
                && b.actors()[target].hp() > 0.
            {
                let mut gauge =
                    DamageEvent::new(Some(i), DamageType::Element, amount * c.burn_gauge);
                gauge.element = Some("burn");
                gauge.tags = vec!["module", "ifrit:thermal"];
                b.deal_damage(target, gauge);
            }
        });
}
