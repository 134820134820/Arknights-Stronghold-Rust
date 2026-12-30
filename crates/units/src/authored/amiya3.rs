use super::*;
use simcore_engine::engine::{Battle, Buff, HealOptions, hooks::Hooks};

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
        k.begin_anim = 5. / 30.;
        k.begin_anim_back = Some(7. / 30.);
        k.attack.enabled = true;
        push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
        None
    };
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(std::sync::Arc::new(Hope {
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
        b.hold_aura_on(owner, Watch::ANYONE, move |b| {
            let host = &b.actors()[i];
            let on = host.alive && !host.hidden;
            let casting = on && host.active;
            for (key, stat, amount, on) in [
                ("amiya3:hope", "hpPct", hp, on),
                ("amiya3:hope:regen", "hpRegenRatio", regen, casting),
            ] {
                if amount == 0. {
                    continue;
                }
                let allies = b.aura_allies(i, key, on, |_, _| true);
                let all = 0..b.actors().len();
                b.lease_strongest(
                    all,
                    key,
                    i,
                    amount,
                    |_, j| allies.contains(&j),
                    |_, _| serde_json::json!({(stat): amount}),
                );
            }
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
        });
        h.on_skill_spell.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Hope>().and_then(|c| c.opening) else {
                return;
            };
            let targets = b.unsorted_range_targets(i);
            let atk = targets.len().min(c.cap) as f64 * c.attack_per_hit;
            if atk != 0. {
                b.actor_mut(i)
                    .put(Buff::new("amiya3:s2atk", serde_json::json!({"atkPct":atk})));
            }
            let locked = b.snapshot_targets(i, &targets);
            let owner = (b.actors()[i].deployment(), b.actors()[i].skill_casts());
            b.after_effect(1.1, false, move |b| {
                let a = &b.actors()[i];
                if !a.alive
                    || !a.active
                    || !a.in_skill_state()
                    || a.cannot_use_abilities()
                    || (a.deployment(), a.skill_casts()) != owner
                {
                    return;
                }
                opening_hit(b, i, c, locked);
            });
        });
        h.on_skill_end.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                b.actor_mut(i).remove("amiya3:s2atk");
            }
        });
    }
}

fn opening_hit(
    b: &mut Battle,
    i: usize,
    c: Opening,
    locked: simcore_engine::engine::LaunchSnapshot,
) {
    for target in locked.targets {
        let j = target.actor;
        if !b.actors()[j].alive || b.actors()[j].deployment() != target.deployment {
            continue;
        }
        if c.duration > 0. {
            // S2 applies flat attack-speed and percentage
            // movement-speed changes together on hit.
            let mut f = Buff::new(
                "amiya3:s2",
                serde_json::json!({"aspd":c.aspd, "movePct": -c.slow}),
            );
            f.left = c.duration;
            f.source = Some(i);
            b.actor_mut(j).put(f);
        }
        let mut hit = b.unit_attack(i).damage(
            DamageType::Arts, b.actors()[i].attack() * c.scale,
            DamagePath::Melee,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags.push("amiya3:open");
        b.deal_damage(j, hit);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_calculate.from_kit::<Hope>(0, false, |b, _, hit| {
        let Some((i, c)) = hit
            .source
            .filter(|_| hit.is_attack() && hit.is_skill)
            .and_then(|i| Some((i, b.actors()[i].unit_config::<Hope>()?)))
            .filter(|(_, c)| c.heal > 0.)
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
