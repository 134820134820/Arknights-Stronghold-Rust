use super::*;
use simcore_engine::engine::{Battle, HealOptions};

pub(super) const SKILLS: &[&str] = &["skchr_highmo_1", "skchr_highmo_2"];

#[derive(Clone, Copy, Debug)]
struct Highmo {
    kill_heal: f64,
    element_heal: f64,
}

#[derive(Debug)]
struct ReapWindow {
    end: f64,
    accepted: usize,
    limit: usize,
    next: f64,
    queued: usize,
}

impl Default for ReapWindow {
    fn default() -> Self {
        Self {
            end: f64::NEG_INFINITY,
            accepted: 0,
            limit: 0,
            next: f64::NEG_INFINITY,
            queued: 0,
        }
    }
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let mut config = Highmo {
        kill_heal: 0.0,
        element_heal: n(&d["namedTalents"][0]["bb"], "value", 0.0),
    };
    if skill.id == "skchr_highmo_1" {
        skill.kind = SkillKind::Instant;
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
        // The number of hits is given only in the skill text ("连续攻击两次"); 2 by default.
        let desc = raw["description"].as_str().unwrap_or("");
        let hits = desc
            .split("连续攻击")
            .nth(1)
            .and_then(|s| s.split('次').next())
            .and_then(|s| if s == "两" { Some(2) } else { s.parse().ok() })
            .unwrap_or(2);
        skill.attack.hits = Some(hits);
    } else {
        for (key, name) in [("atk", "atkPct"), ("prob", "dodgePhys")] {
            if n(bb, key, 0.0) != 0.0 {
                push_mod(&mut skill.mods, name, n(bb, key, 0.0));
            }
        }
        config.kill_heal = n(bb, "hp_ratio", 0.0);
    }
    unit.kit_config = Some(std::sync::Arc::new(config));
    unit.install_owned_hooks = Some(install_highmo);
    Ok(())
}

fn restore(b: &mut Battle, i: usize) {
    let now = b.time();
    let window = b.actor_mut(i).content_mut().get_or_default::<ReapWindow>();
    window.queued += 1;
    if window.queued == 1 {
        let wait = (window.next - now).max(0.);
        b.after_effect(wait, false, move |b| give(b, i));
    }
}

fn give(b: &mut Battle, i: usize) {
    let amount = b.actors()[i].unit_config::<Highmo>().unwrap().element_heal;
    let now = b.time();
    let alive = b.actors()[i].alive;
    let window = b.actor_mut(i).content_mut().get_or_default::<ReapWindow>();
    window.queued = if alive { window.queued - 1 } else { 0 };
    window.next = now + 0.12;
    let more = window.queued > 0;
    if alive {
        b.heal_element(i, amount, None);
    }
    if more {
        b.after_effect(0.12, false, move |b| give(b, i));
    }
}

fn install_highmo(b: &mut Battle, i: usize) {
    let config = b.actors()[i].unit_config::<Highmo>().copied().unwrap();
    if config.element_heal > 0.0 {
        b.hooks_mut()
            .on_damage_output
            .from_unit(i, 0, false, |b, i, j, d, amount| {
                let actor = &b.actors()[i];
                if !actor.alive
                    || actor.hidden
                    || !b.actors()[j].is_enemy()
                    || *amount <= 0.0
                    || !d.is_attack()
                    || d.tags.contains(&"hpLoss")
                    || d.kind == DamageType::Element
                {
                    return;
                }
                let now = b.time();
                let limit = actor.block_capacity().floor() as usize;
                let window = b.actor_mut(i).content_mut().get_or_default::<ReapWindow>();
                if now + 1e-9 >= window.end {
                    if limit == 0 {
                        return;
                    }
                    (window.end, window.accepted, window.limit) = (now + 0.05, 0, limit);
                }
                if window.accepted < window.limit {
                    window.accepted += 1;
                    restore(b, i);
                }
            });
    }
    if config.kill_heal > 0.0 {
        b.hooks_mut()
            .on_kill_victim
            .on_owned(i, 0, false, |b, _, victim| {
                let Some(i) = b.hook_owner() else { return };
                let Some(config) = b.actors()[i].unit_config::<Highmo>().copied() else {
                    return;
                };
                let a = &b.actors()[i];
                if a.alive
                    && !a.hidden
                    && a.active
                    && b.actors()[victim].is_enemy()
                    && b.range_targets_in_index_order(i, false).contains(&victim)
                {
                    let amount = a.max_hp() * config.kill_heal;
                    // This percentage-of-max-HP heal bypasses ordinary healing restrictions.
                    b.heal_with_options(
                        i,
                        i,
                        amount,
                        HealOptions {
                            ignore_heal_free: true,
                            ..HealOptions::SELF
                        },
                    );
                }
            });
    }
}
