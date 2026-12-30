use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::{
    engine::{Battle, Buff, DamageEvent, Flag, SkillActivation},
    math::hypot,
};

pub(super) const SKILLS: &[&str] = &["Skill", "Skill_2"];
#[derive(Debug, Clone, Copy)]
struct Flyer {
    radius: f64,
    reach: f64,
    speed: f64,
    burn: f64,
    fragile: f64,
    flame: f64,
}
const FLAMES: &str = "acloon_s_2";
const SEARCH: f64 = 0.25;
#[derive(Debug, Default)]
struct Hover {
    /// The enemy she flies to, and the time to her next look at it.
    trace: Option<usize>,
    search: f64,
    link: Option<usize>,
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
    k.cast = Ok(SkillCast::without_record(Some(true)));
    k.rule = SkillTrigger::Never;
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
    let radius = n(&raw["stats"], "rangeRadius", 0.);
    p.radius = Some(radius);
    u.init_actor_state = Some(|state| state.insert(Hover::default()));
    u.install_owned_hooks = Some(install_yanyou);
    u.kit_config = Some(std::sync::Arc::new(Flyer {
        radius,
        reach: n(bb, "range_radius", radius),
        speed: n(&raw["stats"], "moveSpeed", 1.) * 0.5,
        burn: n(t, "2.ep_damage_ratio", 0.),
        fragile: n(t, "2.damage_scale", n(t, "2.ep_damage_scale", 1.)),
        flame: n(bb, "atk_scale", 0.),
    }));
    Ok(())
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
/// Follow the highest-priority enemy until it enters attack range. Attacks and channeling hold the caster in place.
fn hover(b: &mut Battle, i: usize, c: Flyer) {
    let (now, dt) = (b.time(), b.dt());
    let a = &b.actors()[i];
    if a.hidden || a.active || a.flag(Flag::Stun) || a.flag(Flag::NoMove) || a.in_attack_state(now) {
        return;
    }
    let (x, y) = a.position();
    let near = |j: usize| b.actors()[j].overlaps_circle(x, y, c.radius);
    let s = a.content.get::<Hover>().unwrap();
    let held = s.trace.filter(|&j| b.can_target_with_profile(i, j));
    let mut search = s.search - dt;
    let mut trace = held;
    let mut reached = false;
    if held.is_none() || search <= 1e-9 {
        trace = held.filter(|&j| near(j)).or_else(|| top_aggro_enemy(b, i));
        reached = trace.is_some_and(near);
        search = if reached { 0. } else { SEARCH };
    }
    let goal = trace.filter(|_| !reached).map(|j| b.actors()[j].position());
    let [r0, r1, c0, c1] = b.battlefield().rect;
    let a = b.actor_mut(i);
    let s = a.content_mut().get_or_default::<Hover>();
    (s.trace, s.search) = (trace, search);
    if let Some((tx, ty)) = goal {
        let (dx, dy) = (tx - x, ty - y);
        let step = (c.speed * dt / hypot(dx, dy).max(1e-9)).min(1.);
        a.set_position((
            (x + dx * step).clamp(c0.into(), c1.into()),
            (y + dy * step).clamp(r0.into(), r1.into()),
        ));
        refresh_keys(b, i, c.radius);
    }
}
/// The enemies under her take more elemental damage.
fn hold_fragile(b: &mut Battle, i: usize, fragile: f64) {
    let a = &b.actors()[i];
    let up = a.alive && !a.hidden;
    let (x, y) = a.position();
    let foes = b.aura_members(
        i,
        "fragile",
        |b, j| {
            let e = &b.actors()[j];
            up && e.is_enemy() && e.alive && !e.hidden && e.overlaps_circle(x, y, 1.5)
        },
        |b, j| !b.actors()[j].is_target_free(),
    );
    b.lease_status_on(&foes, Status::ElementalFragile, i, fragile);
}
fn channel_target(b: &Battle, i: usize, c: Flyer) -> Option<usize> {
    let hp = |j: usize| b.actors()[j].hp();
    b.foes_in_collider_radius(b.actors()[i].position(), c.reach)
        .into_iter()
        .filter(|&j| !b.actors()[j].is_flying() && b.can_target_with_profile(i, j))
        .reduce(|best, j| if hp(j) > hp(best) { j } else { best })
}
fn open_channel(b: &mut Battle, i: usize, c: Flyer) {
    let a = &b.actors()[i];
    if a.active || a.in_attack_state(b.time()) || !b.auto_skill_ready(i) {
        return;
    }
    if let Some(j) = channel_target(b, i, c) {
        b.actor_mut(i).content_mut().get_or_default::<Hover>().link = Some(j);
        if !b.activate_ready_skill(i, SkillActivation::Explicit) {
            b.actor_mut(i).content_mut().get_or_default::<Hover>().link = None;
        }
    }
}
/// Stun or silence on the caster, or death or levitation of the target, ends the link.
fn hold_link(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let free = !a.flag(Flag::Stun) && !a.flag(Flag::Silence);
    let link = a.content.get::<Hover>().and_then(|s| s.link).filter(|&j| {
        let e = &b.actors()[j];
        free && e.alive && !e.hidden && !e.flag(Flag::Levitate)
    });
    let Some(j) = link else {
        b.end_skill(i);
        return;
    };
    if b.actors()[j].buffs().iter().any(|f| f.key == FLAMES) {
        return;
    }
    let mut flames = Buff::new(FLAMES, serde_json::json!({}));
    flames.source = Some(i);
    flames.ticker = Some(Cadence::delayed(1.).ticker(0., burn_around));
    b.actor_mut(j).put(flames);
}
fn drop_link(b: &mut Battle, i: usize) {
    let link = b.actor_mut(i).content_mut().get_or_default::<Hover>().link.take();
    if let Some(j) = link
        && b.actors()[j].buffs().iter().any(|f| f.key == FLAMES && f.source == Some(i))
    {
        b.actor_mut(j).remove(FLAMES);
    }
}
fn burn_around(b: &mut Battle, j: usize, flames: &Buff) {
    let Some(i) = flames.source else { return };
    let Some(c) = b.actors()[i].unit_config::<Flyer>().copied() else {
        return;
    };
    for t in b.centre_foes_in_radius(b.actors()[j].position(), c.reach) {
        let mut d = DamageEvent::classified(
            Some(i), DamageType::Arts, b.actors()[i].attack() * c.flame,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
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
            b.actor_mut(i).set_flying_ally(true);
            refresh_keys(b, i, c.radius);
        }
    });
    if burn > 0. {
        h.on_damage_output.add_element(owner, "burn", burn, "yanyou");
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
            open_channel(b, i, c);
            hover(b, i, c);
        }
    });
    h.on_skill_tick.for_unit(owner, |b, i, _| hold_link(b, i));
    h.on_skill_end.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        drop_link(b, i);
    });
    h.on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            drop_link(b, i);
        }
    });
}

#[test]
fn flame_buildup_classification() {
    let hit = DamageEvent::buildup(1, "burn", 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Element, DamagePath::NotApplicable, AttackType::None),
    );
}
