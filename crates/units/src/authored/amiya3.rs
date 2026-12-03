// server/sim/content/kits/ops/ver-amiya3.js: amiya3.
use super::*;
use simcore_engine::engine::{AttackPath, Battle, Buff, DamageEvent, HealOptions, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_amiya3_1", "skchr_amiya3_2"];

#[derive(Debug)]
struct Hope {
    hp: f64,
    regen: f64,
    heal: f64,
    range: Range,
    opening: Option<Opening>,
}

#[derive(Clone, Copy, Debug)]
struct Opening {
    scale: f64,
    duration: f64,
    aspd: f64,
    slow: f64,
    attack_per_hit: f64,
    cap: usize,
    uses: usize,
}

#[derive(Debug, Default)]
struct Casts {
    count: usize,
    limit: usize,
    volley: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"][0]["bb"];
    let sk = &d["skill"];
    let bb = &sk["bb"];
    let opening = if k.id == SKILLS[1] {
        k.attack.damage = Some(DamageType::True);
        k.max_targets = Some(2);
        unit.attack_condition = Some(|b, i, check| {
            matches!(check, AttackCheck::Target(_))
                || b.actors()[i]
                    .content
                    .get::<Casts>()
                    .is_none_or(|c| !c.volley)
        });
        Some(Opening {
            scale: n(bb, "atk_scale", 1.),
            duration: n(bb, "amiya3_s_2[debuff].duration", 0.),
            aspd: n(bb, "amiya3_s_2[debuff].attack_speed", 0.),
            slow: n(bb, "amiya3_s_2[debuff].move_speed", 0.).abs(),
            attack_per_hit: n(bb, "atk", 0.),
            cap: n(bb, "max_stack_cnt", 0.).max(0.) as usize,
            uses: n(bb, "skill_max_trigger_time", 1.).max(1.) as usize,
        })
    } else {
        k.attack.enabled = true;
        push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
        None
    };
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(Rc::new(Hope {
        hp: n(t, "max_hp", 0.),
        regen: n(t, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        heal: n(&sk["bb"], "heal_scale", 0.),
        range: grid(&sk["rangeGrid"]).unwrap_or_default(),
        opening,
    }));
    Ok(())
}

fn install_owner(b: &mut Battle, owner: usize) {
    let i = owner;
    let c = b.actors()[i].unit_config::<Hope>().unwrap();
    let (hp, regen, opening) = (c.hp, c.regen, c.opening.is_some());
    if hp != 0. || regen != 0. {
        b.every_owned_effect(owner, 0.25, true, move |b| {
            let host = &b.actors()[i];
            if !host.alive || host.hidden {
                return true;
            }
            let mut mods = serde_json::Map::new();
            if hp != 0. {
                mods.insert("hpPct".into(), hp.into());
            }
            if regen != 0. && host.active {
                mods.insert("hpRegenRatio".into(), regen.into());
            }
            for j in 0..b.actors().len() {
                let a = b.actor_mut(j);
                if !a.alive || a.is_enemy() || a.device || (i != j && a.is_isolated()) {
                    continue;
                }
                if a.buffs.iter().any(|f| {
                    f.key == "amiya3:hope"
                        && f.source != Some(i)
                        && f.left > 0.05
                        && f.mods()["hpPct"].as_f64().unwrap_or(0.) > hp
                }) {
                    continue;
                }
                let mut buff = Buff::new("amiya3:hope", Value::Object(mods.clone()));
                buff.source = Some(i);
                buff.left = 0.25 + 0.1;
                a.put(buff);
            }
            true
        });
    }
    let h = b.hooks_mut();
    if opening {
        h.on_sp_gain
            .on_owned(owner, 0, false, |b, i, amount, _, _| {
                if b.hook_owner() == Some(i)
                    && !b.actors()[i].active
                    && b.actors()[i]
                        .content
                        .get::<Casts>()
                        .is_some_and(|c| c.count >= c.limit)
                {
                    *amount = 0.;
                }
            });
        h.on_skill_open.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Hope>().and_then(|c| c.opening) else {
                return;
            };
            let casts = b.actor_mut(i).content_mut().get_or_default::<Casts>();
            casts.count += 1;
            casts.limit = c.uses;
            casts.volley = true;
            let mut count = 0;
            for j in b.unsorted_range_targets(i) {
                if !b.actors()[j].alive {
                    continue;
                }
                let mut hit =
                    DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack() * c.scale);
                hit.is_attack = true;
                hit.is_skill = true;
                hit.path = Some(AttackPath::Melee);
                hit.tags.push("amiya3:open");
                let hp = b.actor_mut(j).effective_max_hp();
                let before = b.actors()[j].hp().min(hp);
                b.deal_damage(j, hit);
                if b.actors()[j].hp() < before {
                    count += 1;
                }
                if b.actors()[j].alive && c.duration > 0. {
                    // skill_attribute_modifiers.tsv skchr_amiya3_2 MeleeAttack _activeBuffs amiya3_s_2[debuff]: ATTACK_SPEED
                    // ADDITION and MOVE_SPEED MULTIPLIER in the same buff.
                    let mut f = Buff::new(
                        "amiya3:s2",
                        serde_json::json!({"aspd":c.aspd, "movePct": -c.slow}),
                    );
                    f.left = c.duration;
                    f.source = Some(i);
                    b.actor_mut(j).put(f);
                }
            }
            let atk = count.min(c.cap) as f64 * c.attack_per_hit;
            if atk != 0. {
                b.actor_mut(i)
                    .put(Buff::new("amiya3:s2atk", serde_json::json!({"atkPct":atk})));
            }
            b.after_effect(0., false, move |b| {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Casts>()
                    .volley = false;
            });
        });
        h.on_skill_end.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if b.actors()[i]
                .unit_config::<Hope>()
                .is_some_and(|c| c.opening.is_some())
            {
                let a = b.actor_mut(i);
                a.remove("amiya3:s2atk");
                a.content_mut().get_or_default::<Casts>().volley = false;
            }
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    // S1 attack.onHit travels with the shot, even after its caster exits.
    h.on_attack_hit.on(0, false, |b, i, _, impact| {
        let Some(c) = b.actors()[i]
            .unit_config::<Hope>()
            .filter(|c| impact.is_skill() && c.heal > 0.)
        else {
            return;
        };
        let amount = b.actors()[i].attack() * c.heal;
        let targets: Vec<_> = (0..b.actors().len())
            .filter(|&j| {
                let a = &b.actors()[j];
                a.alive
                    && !a.hidden
                    && !a.is_enemy()
                    && !a.device
                    && b.inside_range(i, j, &c.range)
                    && (i == j || !a.is_isolated())
            })
            .collect();
        for j in targets {
            if i == j {
                b.heal_with_options(i, j, amount, HealOptions::SELF);
            } else {
                b.heal(i, j, amount, false);
            }
        }
    });
}
