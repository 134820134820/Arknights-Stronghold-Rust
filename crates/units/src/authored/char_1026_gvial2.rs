use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, CLIP_FRAME, DamageEvent, HealOptions, InjuryReaction, InjurySettled, Pull,
};
use simcore_model::projectile_flight::flight;

const S1: &str = "skchr_gvial2_1";
const S2: &str = "skchr_gvial2_2";
const S3: &str = "skchr_gvial2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Gavial {
    tier5: bool,
    atk: f64,
    def: f64,
    atk_add: f64,
    def_add: f64,
    heal_hp: f64,
    heal_normal: f64,
    heal_low: f64,
    module_hp: f64,
    blocked_vulnerability: f64,
    module_resist: f64,
    heal_on_hit: Option<f64>,
    pull: Option<f64>,
    defer: f64,
    bleed_duration: f64,
    bleed_interval: f64,
}

#[derive(Debug, Default)]
struct Debt(f64);

const DEFER: &str = "gvial:defer";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let s2 = skill.id == S2;
    let s3 = skill.id == S3;
    // S2 always uses the tier-5 kit and S3 the tier-4 one; S1 follows the piece's tier.
    let tier5 = s2 || (!s3 && n(d, "tier", 0.) == 5.);
    attack_bonus(skill, bb);
    if s2 {
        skill.range = grid(&d["skill"]["rangeGrid"]);
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
        let block = n(bb, "block_cnt", 0.);
        if block != 0. {
            push_mod(&mut skill.mods, "blockCnt", block);
        }
    }
    if s3 {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 2.));
    }
    // The talent defaults differ between the two tiers' kits.
    unit.install_owned_hooks = Some(install_gavial);
    unit.kit_config = Some(std::sync::Arc::new(Gavial {
        tier5,
        atk: n(t0, "atk", if tier5 { 0. } else { 0.1 }),
        def: n(t0, "def", if tier5 { 0. } else { 0.1 }),
        atk_add: n(t0, "atk_add", if tier5 { 0. } else { 0.04 }),
        def_add: n(t0, "def_add", if tier5 { 0. } else { 0.04 }),
        heal_hp: n(t1, "hp_ratio", 0.5),
        heal_normal: n(t1, "heal_scale_1", if tier5 { 1. } else { 1.2 }),
        heal_low: n(t1, "heal_scale_2", if tier5 { 1. } else { 1.4 }),
        blocked_vulnerability: n(t1, "damage_scale", 1.),
        module_hp: n(tb, "hp_ratio", 0.),
        module_resist: n(tb, "damage_resistance", 0.),
        heal_on_hit: (skill.id == S1).then(|| n(bb, "heal_scale", 0.3)),
        pull: s2.then(|| n(bb, "attack@force", 1.)),
        defer: if s3 {
            n(bb, "damage_resistance", 0.5).clamp(0., 0.99)
        } else {
            0.
        },
        bleed_duration: n(bb, "final_duration", 20.),
        bleed_interval: n(bb, "interval", 0.1).max(CLIP_FRAME),
    }));
    Ok(())
}

fn axe(b: &mut Battle, i: usize, c: Gavial) {
    let a = &b.actors()[i];
    let extra = a.blocked_count() as f64;
    let key = if c.tier5 { "gvial2:axe" } else { "gvial:t1" };
    let atk = c.atk + c.atk_add * extra;
    let def = c.def + c.def_add * extra;
    let mut mods = json!({"atkPct": atk, "defPct": def});
    if c.tier5 {
        if let Some(obj) = mods.as_object_mut() {
            obj.retain(|_, value| value.as_f64() != Some(0.));
        }
    }
    b.hold_own(i, key, Some(mods));
}

fn bleed(b: &mut Battle, i: usize, buff: &Buff) {
    if let Some(ticker) = buff.ticker {
        b.apply_skipped_loss(i, ticker.data, None, &[]);
    }
}

fn install_gavial(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Gavial>().unwrap();
    if c.tier5 || c.module_resist > 0. {
        b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let c = *b.actors()[i].unit_config::<Gavial>().unwrap();
                physical_guard(b, i, c.module_hp, c.module_resist);
                if c.tier5 {
                    axe(b, i, c);
                }
            }
        });
    }
    b.hold_block_aura_on(i, Watch::ANYONE, move |b| {
        if b.actors()[i].alive && !b.actors()[i].hidden {
            axe(b, i, c);
        }
    });
    let h = b.hooks_mut();
    h.on_heal.modifier(i, 0, |b, _, i, amount, _| {
        if b.hook_owner() == Some(i) {
            let c = b.actors()[i].unit_config::<Gavial>().unwrap();
            *amount *= if b.actors()[i].hp_ratio() < c.heal_hp {
                c.heal_low
            } else {
                c.heal_normal
            };
        }
    });
    if c.blocked_vulnerability > 1. {
        // Enemies she blocks take more physical damage from any source.
        h.on_damage_hit.on_owned(i, 0, false, |b, j, hit| {
            let Some(i) = b.hook_owner() else { return };
            if hit.kind == DamageType::Phys && b.actors()[j].blocker() == Some(i) {
                hit.multiplier *= b.actors()[i].unit_config::<Gavial>().unwrap().blocked_vulnerability;
            }
        });
    }
    if c.module_resist > 0. {
        h.on_hp_tick(i, |b, i, _| {
            let c = *b.actors()[i].unit_config::<Gavial>().unwrap();
            physical_guard(b, i, c.module_hp, c.module_resist);
        });
    }
    if c.defer > 0. {
        h.on_skill_open.on_owned(i, 0, false, |b, i, k| {
            if b.hook_owner() == Some(i) && k.id == S3 {
                b.actor_mut(i).content_mut().get_or_default::<Debt>().0 = 0.;
                let mut buff = Buff::new(DEFER, Value::Null);
                buff.injury.priority = -3000;
                buff.injury.reaction = Some(InjuryReaction {
                    ready: |_, _, _| true,
                    apply: defer_damage,
                });
                b.actor_mut(i).put(buff);
            }
        });
        h.on_before_skill_cleanup.on_owned(i, 0, false, cleanup);
    }
    if c.heal_on_hit.is_some() {
        h.on_damage_applied.from_unit(i, 0, false, |b, i, j, _, amount, _| {
            let a = &b.actors()[i];
            if j == i || !a.active || !a.alive {
                return;
            }
            if let Some(ratio) = a.unit_config::<Gavial>().and_then(|c| c.heal_on_hit) {
                b.heal_with_options(i, i, amount * ratio, HealOptions::SELF);
            }
        });
    }
    if c.pull.is_some() {
        h.on_attack_hit.on_owned(i, 0, false, |b, i, j, hit| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Gavial>().copied() else {
                return;
            };
            let target = &b.actors()[j];
            if let Some(force) = c.pull.filter(|_| {
                hit.is_skill() && target.alive && target.is_enemy() && target.blocker().is_none()
            }) {
                let speed = flight("projectile_chr_gvial2_s2").speed;
                b.linked_projectile(i, j, speed, move |b, i, j, _| {
                    let front = b.front(i);
                    b.pull_enemy(i, j, Pull { lets_go: false, silenceable: false, ..Pull::hook(force, front) });
                });
            }
        });
    }
}

fn defer_damage(
    b: &mut Battle,
    i: usize,
    _: Option<usize>,
    _: &DamageEvent,
    damage: &mut f64,
) -> Option<InjurySettled> {
    let before = *damage;
    *damage *= 1. - b.actors()[i].unit_config::<Gavial>()?.defer;
    b.actor_mut(i).content_mut().get_or_default::<Debt>().0 += before - *damage;
    None
}

fn cleanup(b: &mut Battle, i: usize) {
    if b.hook_owner() != Some(i) {
        return;
    }
    b.actor_mut(i).remove(DEFER);
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Gavial>().copied().filter(|c| c.defer > 0.) else {
        return;
    };
    let live = a.alive && !a.hidden;
    let debt = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Debt>().0);
    if live && debt > 0. {
        let mut buff = Buff::new("gvial:bleed", Value::Null);
        buff.left = c.bleed_duration + 1e-6;
        buff.independent_limit = Some(10);
        buff.ticker = Some(Cadence::delayed(c.bleed_interval).ticker(debt * c.bleed_interval / c.bleed_duration, bleed));
        b.actor_mut(i).put(buff);
    }
}
