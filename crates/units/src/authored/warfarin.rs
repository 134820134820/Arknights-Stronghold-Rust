use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, BuffTicker, DeathReason,
};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_bldsk_1", "skchr_bldsk_2"];

#[derive(Debug)]
struct Warfarin {
    bandage: Option<f64>,
    plasma: Option<Plasma>,
    self_sp: f64,
    gift: f64,
    heal_threshold: f64,
    heal_scale: f64,
}
#[derive(Clone, Copy, Debug)]
struct Plasma {
    ratio: f64,
    atk: f64,
    duration: f64,
    interval: f64,
}

/// The bandage heal recovers no attack SP, so an SP cost of N means one in every N+1 heals.
#[derive(Debug, Default)]
struct SkipSp(bool);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"][0]["bb"];
    let tb = &d["traitBb"];
    let bb = &d["skill"]["bb"];
    k.trigger_heal = Some(true);
    let bandage = (k.id == SKILLS[0]).then(|| n(bb, "hp_ratio", 0.15));
    let plasma = if bandage.is_some() {
        // S1 replaces an attack: it is ready once an ally in range is at half HP or less, and heals one of those.
        k.kind = instant_kind(k.charges);
        k.rule = SkillTrigger::Default;
        k.trigger_allies = true;
        k.attack.enabled = true;
        k.attack.heal_hp_at_most = Some(0.5);
        None
    } else {
        k.kind = SkillKind::Instant;
        Some(Plasma {
            ratio: n(bb, "hp_ratio", 0.03),
            atk: n(bb, "atk", 0.),
            duration: n(bb, "duration", 15.) + 1e-6,
            interval: n(bb, "interval", 1.).max(0.1),
        })
    };
    unit.kit_config = Some(Rc::new(Warfarin {
        bandage,
        plasma,
        self_sp: n(t, "bldsk_t_1[self].sp", 2.),
        gift: n(t, "bldsk_t_1[rand].sp", 2.),
        heal_threshold: n(tb, "hp_ratio", 0.),
        heal_scale: n(tb, "heal_scale", 0.),
    }));
    unit.install_owned_hooks = Some(install_owned);
    Ok(())
}

fn plasma(b: &mut Battle, source: usize, target: usize, cfg: Plasma) {
    let mut buff = Buff::new("bldsk:plasma", json!({"atkPct": cfg.atk}));
    buff.left = cfg.duration;
    buff.source = Some(source);
    buff.ticker = Some(BuffTicker {
        interval: cfg.interval,
        acc: 0.,
        data: cfg.ratio,
        tick: |b, target, buff| {
            if let Some(ticker) = buff.ticker {
                let amount = b.actor_mut(target).effective_max_hp() * ticker.data;
                b.apply_skipped_loss(target, amount, None, &["skill", "plasma"]);
            }
        },
    });
    b.actor_mut(target).put(buff);
}

fn pick_ally(b: &mut Battle, source: usize, eligible: impl Fn(&Actor) -> bool) -> Option<usize> {
    let candidates: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(i, a)| {
            if a.is_enemy()
                || !a.alive
                || a.hidden
                || a.is_device()
                || !b.body_in_current_range(source, i)
            {
                return false;
            }
            if i == source {
                return false;
            }
            // Isolated allies are excluded, then the talent checks SP eligibility.
            !a.is_isolated() && eligible(a)
        })
        .map(|(i, _)| i)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    Some(candidates[(b.rng_draw() * candidates.len() as f64).floor() as usize])
}

fn install_owned(b: &mut Battle, i: usize) {
    let cfg = b.actors()[i].unit_config::<Warfarin>().unwrap();
    let low_hp_heal = cfg.heal_scale > 0. && cfg.heal_threshold > 0.;
    let bandage = cfg.bandage.is_some();
    b.hooks_mut()
        .on_death_context
        .on_owned(i, 0, false, |b, enemy, reason, _, _| {
            let Some(i) = b.hook_owner() else { return };
            if reason != DeathReason::Killed || !b.actors()[enemy].is_enemy() {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a
                .unit_config::<Warfarin>()
                .filter(|_| a.alive && !a.hidden && b.body_in_current_range(i, enemy))
            else {
                return;
            };
            let (self_sp, gift) = (c.self_sp, c.gift);
            b.gain_skill_points(i, self_sp, SpSource::Talent, SpGainOptions::default());
            if let Some(target) = pick_ally(b, i, |a| {
                a.skill_definition().is_some_and(|k| {
                    k.kind != SkillKind::Passive
                        && !(a.active
                            && matches!(
                                k.kind,
                                SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                            ))
                })
            }) {
                b.gain_skill_points(target, gift, SpSource::Talent, SpGainOptions::default());
            }
        });
    if low_hp_heal {
        b.hooks_mut()
            .on_heal
            .on_owned(i, 0, false, |b, i, t, amount, _| {
                let owner = b.hook_owner().unwrap();
                if i != Some(owner) {
                    return;
                }
                let i = owner;
                if let Some(cfg) = b.actors()[i].unit_config::<Warfarin>()
                    && i != t
                    && cfg.heal_scale > 0.
                    && cfg.heal_threshold > 0.
                    && b.actors()[t].hp_ratio() <= cfg.heal_threshold + 1e-9
                {
                    *amount *= cfg.heal_scale;
                }
            });
    }
    if bandage {
        b.hooks_mut().on_sp_gain.on_owned(i, 0, false, |b, i, amount, source, _| {
            if b.hook_owner() != Some(i) || source != SpSource::Attack {
                return;
            }
            let skip = b.actor_mut(i).content_mut().get_or_default::<SkipSp>();
            if skip.0 {
                skip.0 = false;
                *amount = 0.;
            }
        });
        b.hooks_mut()
            .on_attack
            .on_owned(i, 0, false, |b, i, targets, is_skill, _| {
                if b.hook_owner() != Some(i) || !is_skill || !b.actors()[i].active {
                    return;
                }
                let Some(ratio) = b.actors()[i]
                    .unit_config::<Warfarin>()
                    .and_then(|c| c.bandage)
                else {
                    return;
                };
                // The skill is this one attack: it ends at the strike, and the heal recovers no attack SP.
                b.actor_mut(i).content_mut().get_or_default::<SkipSp>().0 = true;
                if let Some(&t) = targets.first()
                    && b.actors()[t].alive
                {
                    let amount = b.actor_mut(t).effective_max_hp() * ratio;
                    b.heal(i, t, amount, false);
                }
                b.end_skill(i);
            });
    } else {
        // S2 picks a random ally when the cast starts and buffs it when the spell fires.
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) || b.actors()[i].unit_config::<Warfarin>().and_then(|c| c.plasma).is_none() {
                    return;
                }
                let target = pick_ally(b, i, |_| true);
                b.set_spell_targets(i, target.into_iter().collect());
            });
        b.hooks_mut()
            .on_skill_spell
            .on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                if let Some(cfg) = b.actors()[i]
                    .unit_config::<Warfarin>()
                    .and_then(|c| c.plasma)
                {
                    plasma(b, i, i, cfg);
                    for target in b.spell_targets(i) {
                        if b.actors()[target].alive {
                            plasma(b, i, target, cfg);
                        }
                    }
                }
            });
    }
}
