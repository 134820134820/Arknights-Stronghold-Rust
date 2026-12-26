use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Attr, Battle, Buff, CLIP_FRAME, DamageEvent, EnemyShotTarget, Flag, hooks::Hooks,
};
use simcore_model::projectile_flight::flight;

const S1: &str = "skchr_phenxi_1";
const S2: &str = "skchr_phenxi_2";
const S3: &str = "skchr_phenxi_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

/// The second frame of the shot (its event is at 0.033333 s).
const S3_EVENT: f64 = 2. * CLIP_FRAME;

const PEAK: &str = "talent:phenxi:peak";
const SPEED: &str = "talent:phenxi:aspd";

#[derive(Clone, Copy, Debug)]
struct Fiammetta {
    bleed: f64,
    floor: f64,
    bleed_interval: f64,
    peak_atk: [f64; 2],
    peak_hp: [f64; 2],
    aspd: f64,
    skill_aspd: f64,
    blocked_scale: f64,
    blast: f64,
    mark: f64,
    spacing: f64,
    core: f64,
}

#[derive(Debug, Default)]
struct Firing {
    cast_at: Option<f64>,
    cooldown: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    // With the ISW module only the base talents apply.
    let isw = d["loadout"]["moduleId"] == "uniequip_004_phenxi";
    let bbs = &d["namedTalents"];
    let t0 = if isw && d["baseTalents"][0].is_object() {
        &d["baseTalents"][0]
    } else {
        &bbs[0]["bb"]
    };
    let t1 = if isw && d["baseTalents"][1].is_object() {
        &d["baseTalents"][1]
    } else {
        &bbs[1]["bb"]
    };
    let tb = &d["traitBb"];
    let pierce = n(tb, "def_penetrate_fixed", 0.);
    if pierce != 0. {
        unit.talents.push(Talent::Permanent {
            key: "trait:phenxi:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), pierce)],
        });
    }
    unit.profile.splash_radius = 1.; // in tiles
    match k.id.as_str() {
        S1 => {
            attack_bonus(k, bb);
            k.attack.can_hit_fly = Some(false); // S1 cannot hit flying enemies
            k.attack.splash_hits_fly = true;
        }
        S2 => k.kind = SkillKind::Instant,
        _ => {
            k.kind = SkillKind::Toggle;
            k.attack.no_attack = true;
        }
    }
    let low = n(bb, "attack@atk_scale_2", 1.);
    unit.kit_config = Some(std::sync::Arc::new(Fiammetta {
        bleed: n(t0, "hp_ratio", 0.),
        floor: n(t0, "min_hp_ratio", 0.),
        bleed_interval: n(t0, "interval", 0.1).max(0.05),
        peak_atk: [
            n(t0, "phenxi_t_1[peak_1].peak_performance.atk", 0.),
            n(t0, "phenxi_t_1[peak_2].peak_performance.atk", 0.),
        ],
        peak_hp: [
            n(t0, "phenxi_t_1[peak_1].peak_performance.hp_ratio", 0.5),
            n(t0, "phenxi_t_1[peak_2].peak_performance.hp_ratio", 0.8),
        ],
        aspd: n(t1, "attack_speed", 0.),
        skill_aspd: n(t1, "phenxi_e_t_2[in_skill].attack_speed", 0.),
        blocked_scale: n(tb, "atk_scale", 1.),
        blast: if k.id == S2 {
            n(bb, "atk_scale", 1.)
        } else {
            n(bb, "attack@atk_scale", low).max(low)
        },
        mark: if k.id == S2 {
            n(bb, "atk_scale_2", n(bb, "atk_scale", 1.))
        } else {
            low
        },
        spacing: n(bb, "dist", 0.),
        core: n(bb, "attack@dist", 1.1),
    }));
    Ok(())
}

fn direction(dir: &str) -> (f64, f64) {
    match dir {
        "UP" => (0., 1.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => (1., 0.),
    }
}

fn blast(
    b: &mut Battle,
    i: usize,
    point: (f64, f64),
    radius: f64,
    scale: f64,
    tag: &'static str,
    outer: Option<(f64, f64)>,
) {
    for j in b.foes_overlapping_circle(point, radius) {
        let a = &b.actors()[i];
        let (x, y) = b.actors()[j].position();
        let mut damage = scale;
        if let Some((core, low)) = outer
            && simcore_engine::math::hypot(x - point.0, y - point.1) > core + 1e-9
        {
            damage = low;
        }
        let mut hit = DamageEvent::new(
            Some(i),
            DamageType::Phys,
            a.attack() * damage * a.mul(Attr::AtkScaleMul),
        );
        hit.is_skill = true;
        if outer.is_some() {
            hit.is_attack = true;
            hit.off_target = true;
        }
        hit.tags = vec!["skill", tag];
        b.deal_damage(j, hit);
    }
}

fn fire_shell(b: &mut Battle, i: usize, c: Fiammetta) {
    let a = &b.actors()[i];
    let (x, y) = a.position();
    let (dx, dy) = direction(&a.dir);
    let point = move |d| (x + dx * d, y + dy * d);
    // The S2 shell flies 4 tiles ahead at 8 tiles per second and explodes in a radius of 1.5.
    let end = point(4.);
    b.enemy_projectile(
        i,
        EnemyShotTarget::Point(end.0, end.1),
        8.,
        false,
        move |b, _, _, _| {
            blast(b, i, end, 1.5, c.blast, "phenxi:s2", None);
        },
    );
    if c.spacing > 0. {
        for k in 1.. {
            let dist = c.spacing * f64::from(k);
            if dist >= 4. - 1e-9 {
                break;
            }
            let position = point(dist);
            b.after_effect(dist / 8., false, move |b| {
                b.after_effect(0.8, false, move |b| {
                    blast(b, i, position, 1.1, c.mark, "phenxi:mark", None)
                });
            });
        }
    }
}

fn fire_s3(b: &mut Battle, i: usize, c: Fiammetta) {
    let a = &b.actors()[i];
    let (dx, dy) = direction(&a.dir);
    let (r, col) = a.tile();
    // The farthest tile of her range straight ahead of her.
    let point = b
        .range_tiles_of(i)
        .filter_map(|(tr, tc)| {
            let dr = f64::from(tr - r);
            let dc = f64::from(tc - col);
            let ahead = dc * dx + dr * dy;
            (ahead >= 0. && dr * dx == dc * dy).then_some((ahead as i32, tc, tr))
        })
        .max();
    let Some((_, x, y)) = point else { return };
    let point = (f64::from(x), f64::from(y));
    let seq = b.actors()[i].deployment();
    // The strike, at most at its own speed; then the shell appears on the tile and bursts as its life ends,
    // however far the tile is.
    b.after_effect(S3_EVENT, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.deployment() != seq || !a.active || a.flag(Flag::Stun) {
            return;
        }
        b.record_skill_attack(i);
        b.after_effect(flight("projectile_chr_phenxi_s3").life, false, move |b| {
            // S3's radius.
            blast(b, i, point, 2., c.blast, "phenxi:s3", Some((c.core, c.mark)));
        });
    });
}

fn sync_peak(b: &mut Battle, i: usize, c: Fiammetta) {
    let a = &b.actors()[i];
    let hp = a.hp_ratio();
    let scale = if !a.alive || a.hidden {
        0.
    } else if hp > c.peak_hp[1] {
        c.peak_atk[1]
    } else if hp > c.peak_hp[0] {
        c.peak_atk[0]
    } else {
        0.
    };
    sync_buff(b, i, PEAK, "atkPct", scale);
}

fn sync_speed(b: &mut Battle, i: usize, c: Fiammetta) {
    let a = &b.actors()[i];
    let value = if !a.alive || a.hidden {
        0.
    } else if a.active && a.skill_definition().is_some_and(|k| k.id != S2) {
        c.skill_aspd
    } else {
        c.aspd
    };
    sync_buff(b, i, SPEED, "aspd", value);
}

fn sync_buff(b: &mut Battle, i: usize, key: &str, modifier: &str, value: f64) {
    let a = b.actor_mut(i);
    let current = a
        .buffs()
        .iter()
        .find(|buff| buff.key == key)
        .and_then(|buff| buff.mods()[modifier].as_f64())
        .unwrap_or(0.);
    if value == 0. {
        if current != 0. {
            a.remove(key);
        }
    } else if value != current {
        a.put(Buff::new(key, json!({modifier: value})));
    }
}

pub(super) fn install(h: &mut Hooks) {
    // The bleeding starts at the end of the entrance.
    h.on_located.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() else {
            return;
        };
        if c.bleed > 0. {
            let seq = b.actors()[i].deployment();
            b.every_owned_effect(i, c.bleed_interval, false, move |b| {
                let a = &b.actors()[i];
                if !a.alive || a.hidden || a.deployment() != seq {
                    return false;
                }
                if a.hp() > 1. && (c.floor <= 0. || a.hp_ratio() > c.floor) {
                    let loss = (a.hp() * c.bleed - 1e-9).ceil();
                    b.pay_nonlethal_hp_cost(i, loss);
                }
                true
            });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() else {
            return;
        };
        // Also runs at the opening deployment, before the 灵巧 aura is refreshed.
        sync_peak(b, i, c);
        sync_speed(b, i, c);
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            if let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() {
                sync_peak(b, i, c);
                sync_speed(b, i, c);
            }
        }
    });
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Fiammetta>().is_some() {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                let Some(i) = b.hook_owner() else { return };
                if let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() {
                    sync_peak(b, i, c);
                    sync_speed(b, i, c);
                }
            });
        }
    });
    h.on_skill_spell.on(0, false, |b, i, k| {
        if k.id == S2 && let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() {
            fire_shell(b, i, c);
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        let Some(_) = b.actors()[i].unit_config::<Fiammetta>().copied() else {
            return;
        };
        match k.id.as_str() {
            S2 => {
                let now = b.time();
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Firing>()
                    .cast_at = Some(now);
            }
            S3 => {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Firing>()
                    .cooldown = 0.
            }
            _ => {}
        }
    });
    h.on_skill_start.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() {
            sync_speed(b, i, c);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Fiammetta>().copied() {
            sync_speed(b, i, c);
        }
    });
    h.on_before_attack.on(100, false, |b, i, targets, _, _| {
        let now = b.time();
        if let Some(state) = b.actor_mut(i).content_mut().get_mut::<Firing>()
            && state.cast_at == Some(now)
        {
            state.cast_at = None;
            targets.clear();
        }
    });
    h.on_skill_tick.on_kit::<Fiammetta>(|b, i, k| {
        let dt = b.dt();
        let a = &b.actors()[i];
        if k.id != S3 || !a.alive || a.hidden || a.flag(Flag::Stun) {
            return;
        }
        let Some(c) = a.unit_config::<Fiammetta>().copied() else {
            return;
        };
        // S3 plays its 20-frame clip at up to its own speed.
        let clip: f64 = 20. / 30.;
        let interval = a.attack_spacing(clip.min(a.interval()), false);
        let disarmed = a.flag(Flag::Disarm);
        let firing = b.actor_mut(i).content_mut().get_or_default::<Firing>();
        firing.cooldown -= dt;
        if firing.cooldown <= 1e-9 && !disarmed {
            firing.cooldown = interval;
            fire_s3(b, i, c);
        }
    });
    h.on_damage_hit.on(0, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        if hit.kind != DamageType::Element
            && b.actors()[j].is_enemy()
            && b.actors()[j].blocker().is_some()
            && let Some(c) = b.actors()[i].unit_config::<Fiammetta>()
        {
            hit.amount *= c.blocked_scale;
        }
    });
}
