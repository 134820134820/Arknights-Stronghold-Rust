use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, StatusEvent};

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_sntlla_2"];

#[derive(Debug, Clone, Copy)]
struct Sntlla {
    after: f64,
    attack: f64,
    resist: f64,
    scale: f64,
    cold: f64,
}
#[derive(Debug, Default)]
struct Ice {
    cd: f64,
    row: usize,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    if k.id == SKILLS[0] {
        attack_bonus(k, bb);
        push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
    } else {
        bat_layered(
            &d["skill"],
            &mut k.mods,
            (n(bb, "base_attack_time", 0.) / u.stats.bat).max(-0.9),
        );
        k.range = grid(&d["skill"]["rangeGrid"]);
        k.attack.enabled = true;
        k.attack.no_attack = true;
    }
    u.kit_config = Some(std::sync::Arc::new(Sntlla {
        after: n(t, "interval", 20.),
        attack: n(t, "atk", 0.),
        resist: (-n(t, "one_minus_status_resistance", 0.)).clamp(0., 1.),
        scale: n(bb, "attack@atk_scale", 1.),
        cold: n(bb, "attack@cold", 0.),
    }));
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Sntlla>().copied() else {
            return;
        };
        b.every_owned_effect(i, 0.5, false, move |b| {
            let a = &b.actors()[i];
            if a.alive
                && b.time() - a.deployed_at() >= c.after - 1e-9
                && !a.buffs.iter().any(|f| f.key == "sntlla:born")
            {
                let mods = if c.attack == 0. {
                    json!({})
                } else {
                    json!({"atkPct":c.attack})
                };
                b.actor_mut(i).put(Buff::new("sntlla:born", mods));
                if c.resist > 0. {
                    let mut s = StatusEvent::new(Status::Resist, f64::INFINITY);
                    s.value = Some(c.resist);
                    b.apply_status(Some(i), i, s);
                }
            }
            true
        });
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == SKILLS[1] {
            b.actor_mut(i).content_mut().insert(Ice::default());
        }
    });
    h.on_skill_tick.on(0, false, |b, i, k| {
        if k.id != SKILLS[1] {
            return;
        }
        let a = b.actor_mut(i);
        let dt = a.dt();
        let ice = a.content_mut().get_or_default::<Ice>();
        ice.cd = (ice.cd - dt).max(0.);
        if ice.cd > 1e-9 {
            return;
        }
        let row = ice.row;
        if !a.alive
            || a.hidden
            || a.flag(Flag::Stun)
            || a.flag(Flag::Disarm)
            || !b.range_has(i, false, 1)
        {
            return;
        }
        let a = &b.actors()[i];
        let (r, c) = a.tile();
        // The attack picks one of several abilities at random, none with a clip.
        let interval = a.attack_spacing(a.interval(), true);
        b.actor_mut(i).content_mut().get_or_default::<Ice>().cd = interval;
        for offset in 0..3 {
            let line = (row + offset) % 3;
            let cells: Vec<_> = b
                .range_tiles_of(i)
                .filter(|(y, x)| {
                    let lateral = match b.actors()[i].dir.as_str() {
                        "UP" => c - x,
                        "DOWN" => x - c,
                        "LEFT" => r - y,
                        _ => y - r,
                    };
                    lateral == [1, -1, 0][line]
                })
                .collect();
            if cells.is_empty() {
                continue;
            }
            let (y, x) = cells[(b.rng_draw() * cells.len() as f64) as usize];
            b.actor_mut(i).content_mut().get_or_default::<Ice>().row = (line + 1) % 3;
            b.record_skill_attack(i);
            b.after_effect(0.3, false, move |b| impact(b, i, x as f64, y as f64));
            break;
        }
    });
}
fn impact(b: &mut Battle, i: usize, x: f64, y: f64) {
    let cfg = *b.actors()[i].unit_config::<Sntlla>().unwrap();
    let mut hit = vec![];
    for j in b.foes_overlapping_circle((x, y), 1.5) {
        let mut d = DamageEvent::new(
            Some(i),
            DamageType::Arts,
            b.actors()[i].attack() * cfg.scale,
        );
        d.is_attack = true;
        d.is_skill = true;
        d.off_target = true;
        d.tags = vec!["skill", "iceSpike"];
        b.deal_damage(j, d);
        if b.actors()[j].alive && cfg.cold > 0. {
            b.apply_status(Some(i), j, StatusEvent::new(Status::Cold, cfg.cold));
        }
        if b.actors()[j].alive {
            hit.push(j);
        }
    }
    if !hit.is_empty() {
        b.emit_skill_attack(i, &hit);
    }
}
