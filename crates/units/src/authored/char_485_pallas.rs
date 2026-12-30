use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, Flag, HealOptions, hooks::Hooks};

const S1: &str = "skchr_pallas_1";
const S2: &str = "skchr_pallas_2";
const S3: &str = "skchr_pallas_3";
const PEAK: &str = "talent:pallas:peak";
const FRONT: [[i32; 2]; 2] = [[0, 0], [0, 1]];
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Pallas {
    peak_hp: f64,
    peak_atk: f64,
    heal: f64,
    minos_heal: f64,
    stun: Option<(f64, f64)>,
    blessing: Option<Blessing>,
}

#[derive(Clone, Copy, Debug)]
struct Blessing {
    def: f64,
    block: f64,
    hp: f64,
    atk: f64,
}

#[derive(Default, Debug)]
struct Holder(Option<usize>);
#[derive(Default, Debug)]
struct Peak(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let v = |key, fallback| n(bb, key, fallback);
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            skill.attack.hits = Some(2);
            skill.attack.attack_scale = Some(v("atk_scale", 1.));
        }
        S2 => {
            attack_bonus(skill, bb);
            skill.range_extend = Some(v("ability_range_forward_extend", 0.).round().max(0.) as i32);
            skill.attack.enabled = true;
        }
        S3 => {
            attack_bonus(skill, bb);
            skill.max_targets = Some(v("attack@max_target", 3.).max(1.) as usize);
        }
        _ => unreachable!(),
    }
    unit.kit_config = Some(std::sync::Arc::new(Pallas {
        peak_hp: n(t0, "peak_performance.hp_ratio", 0.8),
        peak_atk: n(t0, "peak_performance.atk", 0.),
        heal: n(t1, "value", 0.),
        minos_heal: n(t1, "pallas_e_t_2.value", 0.),
        stun: (skill.id == S2).then(|| (v("attack@buff_prob", 0.), v("attack@stun", 0.))),
        blessing: (skill.id == S3).then(|| Blessing {
            def: v("attack@def", 0.),
            block: v("attack@block_cnt", 0.),
            hp: v("attack@peak_performance.hp_ratio", 0.8),
            atk: v("attack@peak_performance.atk", 0.),
        }),
    }));
    Ok(())
}

fn minos(a: &Actor) -> bool {
    a.is_operator() && super::group_tag::has_group_tag(a, "minos")
}

fn selectable(a: &Actor, source: usize, target: usize) -> bool {
    source == target || !a.flag(Flag::Isolated)
}

fn bless(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Pallas>().and_then(|c| c.blessing) else {
        return;
    };
    let previous = a.content.get::<Holder>().and_then(|h| h.0);
    let holder = if a.active && a.alive {
        let front = a.front_tile();
        Some(
            b.ally_occupying_tile(front)
                .filter(|&j| {
                    let t = &b.actors()[j];
                    j != i
                        && t.is_operator()
                        && !t.is_flying()
                        && b.battlefield().low(front)
                        && selectable(t, i, j)
                })
                .unwrap_or(i),
        )
    } else {
        None
    };
    if previous == holder {
        return;
    }
    let key = format!("skill:pallas:blessing#{}", i + 1);
    if let Some(j) = previous {
        b.actor_mut(j).remove(&key);
    }
    b.actor_mut(i).content_mut().get_or_default::<Holder>().0 = holder;
    if let Some(j) = holder {
        let mut buff = Buff::new(&key, json!({"defPct":c.def,"blockCnt":c.block}));
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
}

fn peak(b: &mut Battle, _: f64, slots: &[usize]) {
    let sources: Vec<_> = slots
        .iter()
        .filter_map(|&i| {
            let a = &b.actors()[i];
            let c = *a.unit_config::<Pallas>()?;
            Some((
                i,
                c,
                a.alive,
                a.active,
                a.content.get::<Holder>().and_then(|h| h.0),
            ))
        })
        .collect();
    if sources.is_empty() {
        return;
    }
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.alive || a.device || a.is_enemy() {
            continue;
        }
        let mut value: f64 = 0.;
        for &(i, c, alive, active, holder) in &sources {
            if !alive || (i != j && a.is_isolated()) {
                continue;
            }
            if c.peak_atk > 0. && a.hp_ratio() > c.peak_hp && minos(a) {
                value = value.max(c.peak_atk);
            }
            if active && holder == Some(j) {
                if let Some(bless) = c
                    .blessing
                    .filter(|bless| bless.atk > 0. && a.hp_ratio() > bless.hp)
                {
                    value = value.max(bless.atk);
                }
            }
        }
        let held = a.buffs().iter().any(|buff| buff.key == PEAK);
        let previous = if held {
            a.content.get::<Peak>().map_or(0., |p| p.0)
        } else {
            0.
        };
        if previous != value {
            let a = b.actor_mut(j);
            if value > 0. {
                a.put(Buff::new(PEAK, json!({"atkPct":value})));
            } else {
                a.remove(PEAK);
            }
            a.content_mut().get_or_default::<Peak>().0 = value;
        }
    }
}

fn heal_formation(b: &mut Battle, i: usize, c: Pallas) {
    for (value, minos_only) in [(c.heal, false), (c.minos_heal, true)] {
        if value <= 0. {
            continue;
        }
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if a.alive
                && !a.hidden
                && !a.device
                && !a.is_enemy()
                && !a.flag(Flag::HealFree)
                && selectable(a, i, j)
                && (if minos_only {
                    minos(a)
                } else {
                    b.inside_range(i, j, &FRONT)
                })
            {
                b.heal_with_options(
                    i,
                    j,
                    value,
                    HealOptions {
                        regen: false,
                        self_heal: i == j,
                        ignore_heal_free: true,
                        tags: None,
                    },
                );
            }
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_taken.from_kit::<Pallas>(0, false, |b, t, d, _| {
        let Some(i) = d.source else {
            return;
        };
        let a = &b.actors()[i];
        if !a.alive || !b.actors()[t].is_enemy() || d.kind == DamageType::Element {
            return;
        }
        if let Some(c) = a.unit_config::<Pallas>().copied() {
            heal_formation(b, i, c);
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, t, impact| {
        if !impact.is_skill() || !b.actors()[t].alive || !b.actors()[t].is_enemy() {
            return;
        }
        if let Some((chance, time)) = b.actors()[i].unit_config::<Pallas>().and_then(|c| c.stun) {
            if b.rng_draw() < chance {
                b.status(i, t, Status::Stun, time);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == S3 {
            bless(b, i);
        }
    });
    h.on_skill_tick.on_kit::<Pallas>(|b, i, k| {
        if k.id == S3 {
            bless(b, i);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| bless(b, i));
    h.on_ally_death.on(0, false, bless);
    h.install_unit.on(0, false, |b, i| {
        #[derive(Debug)]
        struct PeakTick;
        if b.actors()[i].unit_config::<Pallas>().is_some()
            && b.content().get::<PeakTick>().is_none()
        {
            b.content_mut().insert(PeakTick);
            on_kit_tick::<Pallas>(b.hooks_mut(), peak);
        }
    });
}
