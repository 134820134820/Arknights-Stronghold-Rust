use simcore_engine::engine::{Beat, First};
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, CLIP_FRAME, DamageEvent, SpGainOptions, SpSource,
};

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
    sp: Beat,
    dice: Beat,
}

#[derive(Debug, Default)]
struct Scorch {
    first: f64,
    damage: Beat,
    loss: Beat,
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
        let amount = b.actors()[source].attack() * ticker.data;
        let mut hit = DamageEvent::classified(
            Some(source), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        hit.tags = vec!["dot", "skill", "ifrit:burn"];
        hit.is_skill = true;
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
        burn.ticker = Some(Cadence::delayed(1.).ticker(c.pyro_scale, pyro_burn));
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
            let mut hit = DamageEvent::classified(
                Some(i),
                DamageType::Arts,
                b.actors()[i].attack() * c.scorch_scale,
                DamagePath::Melee,
                AttackType::Normal,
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
    if state.damage.advance(dt, Cadence::new(1., First::After(state.first))) {
        scorch(b, i, c);
    }
    let a = b.actor_mut(i);
    let max_hp = a.max_hp();
    let alive = a.alive;
    let state = a.content_mut().get_or_default::<Scorch>();
    if alive && c.hp_ratio > 0. && state.loss.advance(dt, Cadence::delayed(1.)) {
        b.apply_skipped_loss(i, max_hp * c.hp_ratio, Some(i), &["skill", SCORCH]);
    }
}

fn tick_rhine(b: &mut Battle, i: usize, c: Ifrit) {
    let dt = b.dt();
    if !b.actors()[i].alive {
        return;
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Rhine>();
    let sp = state.sp.advance_many(dt, Cadence::delayed(c.sp_interval), 8);
    let dice = state.dice.advance_many(dt, Cadence::delayed(c.dice_interval), 8);
    if c.sp > 0. {
        for _ in 0..sp {
            b.gain_skill_points(i, c.sp, SpSource::Talent, SpGainOptions::default());
        }
    }
    if c.dice_sp > 0. && c.dice_prob > 0. {
        for _ in 0..dice {
            if b.rng_draw() < c.dice_prob {
                b.gain_skill_points(i, c.dice_sp, SpSource::Talent, SpGainOptions::default());
            }
        }
    }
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
                let foes = b.aura_foes(i, MELT, up, |e| !e.is_target_free());
                let all = 0..b.actors().len();
                b.lease_strongest(
                    all,
                    &melt,
                    i,
                    c.melt,
                    |_, j| foes.contains(&j),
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
                first: next,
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
    h.on_damage_output.from_kit::<Ifrit>(0, false, |b, target, hit, _| {
        let Some(i) = hit.source else { return };
        let (a, e) = (&b.actors()[i], &b.actors()[target]);
        let Some(c) = a.unit_config::<Ifrit>().filter(|c| c.burst_damage > 0.) else {
            return;
        };
        if e.is_enemy() && (hit.is_attack() || hit.tags.contains(&SCORCH)) && e.in_burn_burst() {
            let mut damage =
                DamageEvent::classified(
                    Some(i), DamageType::Elemental, a.attack() * c.burst_damage,
                    DamagePath::NotApplicable,
                    AttackType::Buff,
                );
            damage.tags = vec!["dot", "module", MELT];
            damage.element = Some("burn");
            b.deal_damage(target, damage);
        }
    });
    h.on_damage_applied
        .from_kit::<Ifrit>(0, false, |b, target, hit, amount, _| {
            let Some(i) = hit.source else { return };
            let (a, e) = (&b.actors()[i], &b.actors()[target]);
            if let Some(c) = a.unit_config::<Ifrit>().filter(|c| c.burn_gauge > 0.)
                && hit.kind == DamageType::Arts
                && amount > 0.
                && a.alive
                && e.is_enemy()
                && e.hp() > 0.
            {
                let mut gauge =
                    DamageEvent::classified(
                        Some(i), DamageType::Element, amount * c.burn_gauge,
                        DamagePath::NotApplicable,
                        AttackType::None,
                    );
                gauge.element = Some("burn");
                gauge.tags = vec!["module", "ifrit:thermal"];
                b.deal_damage(target, gauge);
            }
        });
}
