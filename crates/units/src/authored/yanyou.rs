use super::*;
use simcore_engine::{
    engine::{Battle, DamageEvent, Flag},
    math::hypot,
};

pub(super) const SKILLS: &[&str] = &["Skill", "Skill_2"];
#[derive(Debug, Clone, Copy)]
struct Flyer {
    radius: f64,
    speed: f64,
    burn: f64,
    fragile: f64,
    flame: f64,
    splash: f64,
}
#[derive(Debug, Default)]
struct Hover {
    lock: Option<usize>,
    pulse: f64,
    dy: f64,
    keys_at: Option<(f64, f64)>,
    keys: Vec<u16>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["enemyRecord"];
    let t = raw["talents"].get("bb").unwrap_or(&raw["talent"]);
    let skills = raw["skills"]
        .as_array()
        .ok_or("missing flying summon skills")?;
    let selected = skills
        .iter()
        .find(|s| s["prefabKey"] == "Skill_2")
        .or_else(|| skills.iter().find(|s| s["prefabKey"] == "Skill"))
        .ok_or("missing channel")?;
    let bb = &selected["bb"];
    // The flyer opens its channel in place and flame_tick applies the hits, so the skill has no cast of its own.
    k.cast = Ok(SkillCast::without_record(Some(true)));
    k.begin_anim = 0.;
    k.kind = SkillKind::Duration;
    k.sp_type = SpType::Time;
    k.cost = n(selected, "cooldown", 0.);
    k.init_sp = (k.cost - n(selected, "initCooldown", k.cost)).max(0.);
    k.duration = n(bb, "hit_duration", 0.);
    k.attack.no_attack = true;
    u.stats.block_count = 0.;
    if u.stats.sp_recovery <= 0. {
        u.stats.sp_recovery = 1.;
    }
    let p = &mut u.profile;
    p.attack = "ranged".into();
    p.damage = DamageType::Arts;
    p.projectile = Projectile::Bolt;
    p.can_hit_fly = true;
    p.no_attack = false;
    p.heal_count = 0;
    p.max_targets = n(t, "1.attack@max_target", 1.).floor().max(1.) as usize;
    let r = n(&raw["stats"], "rangeRadius", 0.);
    u.install_owned_hooks = Some(install_yanyou);
    u.kit_config = Some(std::sync::Arc::new(Flyer {
        radius: if r > 0. { r } else { 2. },
        speed: n(&raw["stats"], "moveSpeed", 1.) * 0.5,
        burn: n(t, "2.ep_damage_ratio", 0.),
        fragile: n(t, "2.damage_scale", n(t, "2.ep_damage_scale", 1.)),
        flame: n(bb, "atk_scale", 0.),
        splash: n(bb, "range_radius", 0.),
    }));
    Ok(())
}
fn lock_of(b: &Battle, i: usize) -> Option<usize> {
    b.actors()[i]
        .content
        .get::<Hover>()?
        .lock
        .filter(|&j| b.can_target_with_profile(i, j))
}
fn top_aggro_enemy(b: &Battle, i: usize) -> Option<usize> {
    let mut best = None;
    for (j, a) in b
        .actors()
        .iter()
        .enumerate()
        .filter(|(j, _)| b.can_target_with_profile(i, *j))
    {
        let key = (-a.s.taunt, b.remaining(j), a.deployment());
        if best.is_none_or(|(_, old): (usize, (f64, f64, u32))| {
            key.0 < old.0
                || key.0 == old.0
                    && (key.1 < old.1 - 1e-9 || (key.1 - old.1).abs() <= 1e-9 && key.2 < old.2)
        }) {
            best = Some((j, key));
        }
    }
    best.map(|(j, _)| j)
}
fn refresh_keys(b: &mut Battle, i: usize, radius: f64) {
    let a = &b.actors()[i];
    if a.content.get::<Hover>().is_some_and(|s| {
        s.keys == a.range_keys()
            && s.keys_at
                .is_some_and(|(x, y)| (x - a.x).abs() < 0.05 && (y - a.y).abs() < 0.05)
    }) {
        return;
    }
    let at = a.position();
    b.set_radius_range(i, radius);
    let keys = b.actors()[i].range_keys().to_vec();
    let s = b.actor_mut(i).content_mut().get_or_default::<Hover>();
    s.keys_at = Some(at);
    s.keys = keys;
}
fn hover(b: &mut Battle, i: usize, c: Flyer) {
    let dt = b.dt();
    let a = &b.actors()[i];
    if !a.hidden
        && !a.flag(Flag::Stun)
        && !a.flag(Flag::NoMove)
        && c.speed > 0.
        && let Some(j) = lock_of(b, i).or_else(|| top_aggro_enemy(b, i))
    {
        let (x, y) = a.position();
        let t = &b.actors()[j];
        let dx = t.x - x;
        let dy = t.y + a.content.get::<Hover>().unwrap().dy - y;
        let d = hypot(dx, dy);
        if d > 0.250001 {
            let step = (d - 0.25).min(c.speed * dt);
            let [r0, r1, c0, c1] = b.battlefield().rect;
            let a = b.actor_mut(i);
            a.hover_to(
                (x + dx / d * step).clamp(c0.into(), c1.into()),
                (y + dy / d * step).clamp(r0.into(), r1.into()),
            );
        }
    }
    refresh_keys(b, i, c.radius);

}
/// The enemies under her take more elemental damage.
fn hold_fragile(b: &mut Battle, i: usize, fragile: f64) {
    let a = &b.actors()[i];
    let at = (a.alive && !a.hidden).then(|| a.position());
    let foes = at.map_or_else(Vec::new, |at| b.foes_overlapping_circle(at, 1.5));
    b.lease_status_on(&foes, Status::ElementalFragile, i, fragile);
}
fn flame_tick(b: &mut Battle, i: usize, c: Flyer) {
    let dt = b.dt();
    let Some(j) = lock_of(b, i).filter(|_| !b.actors()[i].flag(Flag::Silence)) else {
        b.end_skill(i);
        return;
    };
    if b.actors()[i].hidden || b.actors()[i].flag(Flag::Stun) {
        return;
    }
    let s = b.actor_mut(i).content_mut().get_or_default::<Hover>();
    s.pulse += dt;
    if s.pulse < 1. - 1e-9 {
        return;
    }
    s.pulse -= 1.;
    let (x, y) = b.actors()[j].position();
    let mut targets = if c.splash > 0. {
        b.foes_in_radius((x, y), c.splash)
    } else {
        vec![]
    };
    if !targets.contains(&j) {
        targets.insert(0, j);
    }
    for t in targets {
        let mut d = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack() * c.flame);
        d.is_skill = true;
        d.tags.push("flame");
        b.deal_damage(t, d);
    }
}
fn install_yanyou(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Flyer>().unwrap();
    let burn = c.burn;
    if c.fragile > 1. {
        b.hold_aura_on(owner, Watch::ANYONE | Watch::PLACES, move |b| hold_fragile(b, owner, c.fragile - 1.));
    }
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = b.actors()[i].unit_config::<Flyer>().copied() {
            let previous = b.actors()[..i]
                .iter()
                .filter(|a| a.unit_config::<Flyer>().is_some())
                .count();
            let a = b.actor_mut(i);
            a.set_flying_ally(true);
            a.content_mut().insert(Hover {
                dy: if previous == 0 {
                    0.
                } else if previous % 2 == 1 {
                    0.8
                } else {
                    -0.8
                },
                ..Default::default()
            });
            refresh_keys(b, i, c.radius);
        }
    });
    if burn > 0. {
        h.on_damage_applied
            .on_owned(owner, 0, false, |b, j, d, amount, _| {
                let i = b.hook_owner().unwrap();
                if d.source != Some(i) {
                    return;
                }
                if b.actors()[j].is_enemy()
                    && b.actors()[j].hp() > 0.
                    && amount > 0.
                    && !matches!(d.kind, DamageType::Element | DamageType::Elemental)
                    && let Some(c) = b.actors()[i].unit_config::<Flyer>().filter(|c| c.burn > 0.)
                {
                    let mut hit = DamageEvent::new(
                        Some(i),
                        DamageType::Element,
                        b.actors()[i].attack() * c.burn,
                    );
                    hit.element = Some("burn");
                    hit.tags.push("yanyou");
                    b.deal_damage(j, hit);
                }
            });
    }
    h.on_element_hit.on_owned(owner, 0, false, |b, i, d| {
        if b.hook_owner() == Some(i) {
            d.cancel = true;
        }
    });
    h.on_tick.on_owned(owner, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        if a.alive {
            let c = *a.unit_config::<Flyer>().unwrap();
            hover(b, i, c);
        }
    });
    h.on_skill_open.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if b.actors()[i].unit_config::<Flyer>().is_some() {
            let target = b.attack_candidates(i, None).first().copied();
            let s = b.actor_mut(i).content_mut().get_or_default::<Hover>();
            s.lock = target;
            s.pulse = 1.;
            if target.is_none() {
                b.end_skill(i);
            }
        }
    });
    h.on_skill_tick.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = b.actors()[i].unit_config::<Flyer>().copied() {
            flame_tick(b, i, c);
        }
    });
    h.on_skill_end.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Hover>() {
            s.lock = None;
        }
    });
}
