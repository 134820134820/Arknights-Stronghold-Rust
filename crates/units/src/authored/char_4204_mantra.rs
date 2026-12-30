use simcore_engine::engine::{Cadence, Schedule};
use super::*;
use serde_json::Value;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, Flag, Payload};
use simcore_model::{combat::StatusImmunity, grid::Tile, math::hypot};

const S1: &str = "skchr_mantra_1";
const S2: &str = "skchr_mantra_2";
const S3: &str = "skchr_mantra_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// Fixed intervals and projectile parameters.

const GRANT_DELAY: f64 = 0.1;
const JUMP_RADIUS: f64 = 2.;
const JUMP_SPEED: f64 = 3.2;
const S3_CAP: usize = 2;
const STEP: f64 = 0.1;

#[derive(Debug, Clone, Copy)]
struct Mantra {
    scale: f64,
    keep: f64,
    burst_damage: f64,
    gauge_ratio: f64,
    elemental_scale: f64,
    chain_scale: f64,
    jumps: usize,
    max_targets: usize,
    grants: usize,
    stacks_per_grant: usize,
    overflow_interval: f64,
    field_skill: bool,
}

#[derive(Debug, Default)]
struct Gate(Option<Tile>);

#[derive(Debug, Default)]
struct ImmunePalsy(usize);

#[derive(Debug, Default)]
struct Field {
    activation: u32,
    grants: usize,
    tracked: Vec<(usize, Overflow)>,
}

#[derive(Debug)]
struct Overflow {
    /// `remain`: the overflows still to strike.
    count: usize,
    next: Schedule,
    /// `time` in steps since the last strike, while `in_trigger`.
    waited: Option<u32>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    let (base, gauge, elemental) = if skill.id == S2 {
        bat_layered(
            &d["skill"],
            &mut skill.mods,
            (n(bb, "base_attack_time", 0.) / unit.stats.bat).max(-0.9),
        );
        (
            "attack@atk_scale",
            "attack@ep_damage_ratio",
            "attack@element_atk_scale",
        )
    } else {
        ("atk_scale", "ep_damage_ratio", "element_atk_scale")
    };
    let field_skill = skill.id == S3;
    if !field_skill {
        unit.on_landing = Some(|b, landing| {
            let Some(c) = landing.config::<Mantra>(b).copied().filter(|_| landing.is_skill()) else { return };
            let seen = landing.main_target().into_iter().collect();
            chain(b, landing.payload(), landing.point, seen, c.jumps, landing.attack(), c);
        });
    }
    skill.attack.enabled = true;
    if field_skill {
        attack_bonus(skill, bb);
        skill.range = grid(&d["skill"]["rangeGrid"]);
        skill.max_targets = Some(n(bb, "attack@max_target", 1.).max(1.) as usize);
    } else {
        if skill.id == S1 {
            skill.kind = instant_kind(skill.charges);
        }
        skill.attack.attack_scale = Some(n(bb, base, 1.));
    }
    unit.kit_config = Some(std::sync::Arc::new(Mantra {
        scale: n(talent, "atk_scale", 0.),
        keep: n(talent, "prob", 0.),
        burst_damage: n(&d["traitBb"], "damage_scale", 1.),
        gauge_ratio: n(bb, gauge, 0.),
        elemental_scale: n(bb, if field_skill { "atk_scale" } else { elemental }, 0.),
        chain_scale: n(bb, "attack@chain.atk_scale", 1.),
        jumps: n(bb, "chain_times", if field_skill { 1. } else { 0. }).max(0.) as usize,
        max_targets: n(bb, "max_target", 2.).max(1.) as usize,
        grants: n(bb, "max_trigger_cnt", 0.).max(0.) as usize,
        stacks_per_grant: n(bb, "per_active", 1.).max(1.) as usize,
        overflow_interval: n(bb, "interval_projectile_trigger", 1.5),
        field_skill,
    }));
    Ok(())
}

fn element(
    b: &mut Battle,
    i: usize,
    target: usize,
    amount: f64,
    kind: DamageType,
    attack_type: AttackType,
    skill: bool,
    tags: &[&'static str],
    path: DamagePath,
) {
    if amount <= 0. || !b.actors()[target].alive || b.actors()[target].hp() <= 0. {
        return;
    }
    let mut hit = DamageEvent::classified(Some(i), kind, amount, path, attack_type);
    hit.tags = tags.to_vec();
    hit.element = Some("neural");
    hit.is_skill = skill;
    b.deal_damage(target, hit);
}

fn riders(b: &mut Battle, i: usize, target: usize, dealt: f64, c: Mantra) {
    element(
        b,
        i,
        target,
        dealt * c.gauge_ratio,
        DamageType::Element,
        AttackType::None,
        false,
        &["skill", "mantra"],
        DamagePath::NotApplicable,
    );
    if b.actors()[target]
        .buffs()
        .iter()
        .any(|buff| buff.key == "neuralBurst")
    {
        let amount = b.actors()[i].attack() * c.elemental_scale;
        element(
            b,
            i,
            target,
            amount,
            DamageType::Elemental,
            AttackType::Normal,
            true,
            &["skill", "mantra"],
            DamagePath::Ranged,
        );
    }
}

// Nearly equal distances tie by spawn order.
fn nearest(b: &Battle, from: (f64, f64), seen: &[usize]) -> Option<usize> {
    let (x, y) = from;
    let mut best = None;
    let mut distance = f64::INFINITY;
    for (i, e) in b.actors().iter().enumerate() {
        if !e.is_enemy()
            || !e.alive
            || e.hidden
            || e.flag(Flag::Untargetable)
            || e.flag(Flag::Sleep)
            || e.stealthed()
            || seen.contains(&i)
            || !e.overlaps_circle(x, y, JUMP_RADIUS)
        {
            continue;
        }
        let d = hypot(e.x - x, e.y - y);
        if d < distance - 1e-9 {
            best = Some(i);
            distance = d;
        }
    }
    best
}

fn chain(
    b: &mut Battle,
    shot: Payload,
    from: (f64, f64),
    mut seen: Vec<usize>,
    left: usize,
    attack: simcore_engine::engine::AttackCast,
    c: Mantra,
) {
    let Some(target) = (left > 0).then(|| nearest(b, from, &seen)).flatten() else {
        return;
    };
    seen.push(target);
    shot.fly_from(b, from, target, JUMP_SPEED, true, move |b, target, x, y| {
        if let Some(target) = target {
            let mut hit = attack.bind(shot.hit(
                b, DamageType::Arts, shot.attack(b) * c.chain_scale,
                DamagePath::Ranged, AttackType::Normal,
            ));
            hit.is_skill = true;
            hit.tags.push("chain");
            let dealt = b.deal_damage(target, hit);
            if let Some(i) = shot.source(b) {
                riders(b, i, target, dealt, c);
            }
        }
        chain(b, shot, (x, y), seen.clone(), left - 1, attack, c);
    });
}

fn bounce(b: &mut Battle, i: usize, holder: usize, c: Mantra) {
    let amount = b.actors()[i].attack() * c.elemental_scale;
    if amount <= 0. {
        return;
    }
    let shot = b.payload(i);
    let held = b.actors()[holder].alive && b.actors()[holder].hp() > 0.;
    let from = b.actors()[holder].position();
    element(
        b,
        i,
        holder,
        amount,
        DamageType::Elemental,
        AttackType::Normal,
        true,
        &["skill", "mantraOverflow"],
        DamagePath::Ranged,
    );
    bounce_jump(
        b,
        shot,
        from,
        vec![holder],
        c.jumps.min(c.max_targets - usize::from(held)),
        c.elemental_scale,
    );
}

fn bounce_jump(
    b: &mut Battle,
    shot: Payload,
    from: (f64, f64),
    mut seen: Vec<usize>,
    left: usize,
    scale: f64,
) {
    let Some(target) = (left > 0).then(|| nearest(b, from, &seen)).flatten() else {
        return;
    };
    seen.push(target);
    shot.fly_from(
        b,
        from,
        target,
        JUMP_SPEED,
        false,
        move |b, target, x, y| {
            if let (Some(target), Some(i)) = (target, shot.source(b)) {
                element(
                    b,
                    i,
                    target,
                    b.actors()[i].attack() * scale,
                    DamageType::Elemental,
                    AttackType::Normal,
                    true,
                    &["skill", "mantraOverflow"],
                    DamagePath::Ranged,
                );
                bounce_jump(b, shot, (x, y), seen.clone(), left - 1, scale);
            }
        },
    );
}

fn overflow(b: &mut Battle, i: usize, enemy: usize, count: usize) {
    let field = b.actor_mut(i).content_mut().get_or_default::<Field>();
    if let Some((_, rec)) = field.tracked.iter_mut().find(|(j, _)| *j == enemy) {
        rec.count += count;
    }
}

impl Overflow {
    fn trigger(&mut self, interval: f64) -> bool {
        match &mut self.waited {
            Some(steps) if f64::from(*steps) * STEP <= interval + 1e-9 => {
                *steps += 1;
                false
            }
            _ => {
                let strikes = self.count > 0;
                self.waited = strikes.then_some(0);
                self.count -= usize::from(strikes);
                strikes
            }
        }
    }
}

fn palsy_of(actor: &simcore_engine::engine::Actor) -> usize {
    if actor.enemy_immune(StatusImmunity::Palsy) {
        actor.content().get::<ImmunePalsy>().map_or(0, |s| s.0)
    } else {
        actor
            .buffs()
            .iter()
            .find(|b| b.key == "palsy")
            .map_or(0, |b| b.stacks)
    }
}

fn give_palsy(b: &mut Battle, i: usize, enemy: usize, count: usize) {
    if !b.actors()[enemy].alive {
        return;
    }
    if !b.actors()[enemy].enemy_immune(StatusImmunity::Palsy) {
        b.apply_palsy(Some(i), enemy, count);
        return;
    }
    let owner = b.actors().iter().enumerate().find_map(|(j, actor)| {
        (actor.active
            && actor
                .content()
                .get::<Field>()
                .is_some_and(|f| f.tracked.iter().any(|(k, _)| *k == enemy)))
        .then_some(j)
    });
    let cur = palsy_of(&b.actors()[enemy]);
    let cap: usize = if owner.is_some() { S3_CAP } else { 3 }; // 3 is the general palsy stack cap
    let added = count.min(cap.saturating_sub(cur));
    b.actor_mut(enemy)
        .content_mut()
        .insert(ImmunePalsy(cur + added));
    if let Some(j) = owner
        && count > added
    {
        overflow(b, j, enemy, count - added);
    }
}

fn grant(b: &mut Battle, i: usize) {
    let actor = &b.actors()[i];
    let Some(c) = actor
        .unit_config::<Mantra>()
        .copied()
        .filter(|c| c.field_skill && actor.active)
    else {
        return;
    };
    if !actor.content().get::<Field>().is_some_and(|f| f.grants > 0) {
        return;
    }
    let tiles: Vec<_> = b.range_tiles_of(i).collect();
    let targets: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, e)| {
            (e.is_enemy() && e.alive && !e.hidden && tiles.contains(&e.tile())).then_some(j)
        })
        .collect();
    if !targets.is_empty() {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Field>()
            .grants -= 1;
        for j in targets {
            give_palsy(b, i, j, c.stacks_per_grant);
        }
    }
}

fn sync_field(b: &mut Battle, i: usize, c: Mantra) {
    let dt = b.dt();
    let seen: Vec<_> = (0..b.actors().len())
        .filter(|&j| {
            let e = &b.actors()[j];
            e.is_enemy() && e.alive && !e.hidden && b.body_in_current_range(i, j)
        })
        .collect();
    let now = b.time();
    for &j in &seen {
        if b.actors()[j].flag(Flag::Stealth) {
            b.status(i, j, Status::Reveal, 2. * dt + 0.05);
        }
        let field = b.actor_mut(i).content_mut().get_or_default::<Field>();
        if let Some((_, rec)) = field.tracked.iter_mut().find(|(enemy, _)| *enemy == j) {
            if rec.next.due(now) {
                if rec.trigger(c.overflow_interval) {
                    bounce(b, i, j, c);
                }
            }
        } else {
            field.tracked.push((
                j,
                Overflow {
                    count: 0,
                    next: Cadence::delayed(STEP).starting(now),
                    waited: None,
                },
            ));
            let actor = &b.actors()[j];
            let cur = palsy_of(actor);
            if cur > S3_CAP {
                if actor.enemy_immune(StatusImmunity::Palsy) {
                    b.actor_mut(j).content_mut().insert(ImmunePalsy(S3_CAP));
                } else if let Some(mut buff) =
                    actor.buffs().iter().find(|buf| buf.key == "palsy").cloned()
                {
                    buff.stacks = S3_CAP;
                    b.actor_mut(j).put(buff);
                }
                overflow(b, i, j, cur - S3_CAP);
            }
        }
    }
    let field = b.actor_mut(i).content_mut().get_or_default::<Field>();
    let (kept, departed): (Vec<_>, _) = std::mem::take(&mut field.tracked)
        .into_iter()
        .partition(|(j, _)| seen.contains(j));
    field.tracked = kept;
    flush(b, i, departed, c);
}

fn flush(b: &mut Battle, i: usize, records: Vec<(usize, Overflow)>, c: Mantra) {
    for (j, rec) in records {
        // At most 64 bounces per record, as a safety cap.
        for _ in 0..rec.count.min(64) {
            bounce(b, i, j, c);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Mantra>().copied() else {
            return;
        };
        if c.scale <= 0. && c.keep <= 0. {
            return;
        }
        let key = format!("mantra:hush:{}", i + 1);
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let actor = &b.actors()[i];
            let on = actor.alive && !actor.hidden;
            let everyone = c.field_skill && actor.active;
            let all = 0..b.actors().len();
            b.lease_aura(
                all,
                &key,
                None,
                Some(i),
                |b, j| {
                    let e = &b.actors()[j];
                    on && e.is_enemy()
                        && e.alive
                        && !e.hidden
                        && !e.flag(Flag::Untargetable)
                        && (everyone || !(e.flag(Flag::Sleep) || e.stealthed()))
                },
                || {
                    let mut buff = Buff::new(&key, Value::Null);
                    buff.source = Some(i);
                    buff
                },
            );
        });
    });
    h.on_palsy_trigger.on(0, false, |b, j, _, keep| {
        let sources: Vec<_> = b.actors()[j]
            .buffs()
            .iter()
            .filter_map(|buff| {
                buff.key
                    .starts_with("mantra:hush:")
                    .then_some(buff.source)
                    .flatten()
            })
            .collect();
        let mut chance: f64 = 0.;
        for i in sources {
            let actor = &b.actors()[i];
            if let Some(c) = actor
                .unit_config::<Mantra>()
                .copied()
                .filter(|_| actor.alive && !actor.hidden)
            {
                let amount = actor.attack() * c.scale;
                element(
                    b,
                    i,
                    j,
                    amount,
                    DamageType::Elemental,
                    AttackType::Buff,
                    false,
                    &["talent", "dot", "mantraHush"],
                    DamagePath::NotApplicable,
                );
                chance = chance.max(c.keep);
                if !b.actors()[j].alive {
                    return;
                }
            }
        }
        if chance > 0. && b.rng_draw() < chance {
            *keep = true;
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        let a = &b.actors()[i];
        if a.unit_config::<Mantra>().is_none() {
            return;
        }
        let (r, c) = a.tile();
        // Break distance ties by facing, then by distance from the center line.
        let dir = a.direction().to_owned();
        let dist = |&(y, x): &Tile| {
            let (up, right) = (y - r, x - c);
            let (ahead, aside) = match dir.as_str() {
                "UP" => (up, right),
                "DOWN" => (-up, right),
                "LEFT" => (-right, up),
                _ => (right, up),
            };
            (up.abs() + right.abs(), ahead < 0, aside.abs())
        };
        let mut best = Vec::new();
        for tile in b.enemy_start_tiles() {
            if best.first().is_some_and(|old| dist(old) > dist(&tile)) {
                best.clear();
            }
            if best.first().is_none_or(|old| dist(old) == dist(&tile)) {
                best.push(tile);
            }
        }
        let choice = if best.len() > 1 {
            (b.rng_draw() * best.len() as f64) as usize
        } else {
            0
        };
        b.actor_mut(i)
            .content_mut()
            .insert(Gate(best.get(choice).copied()));
    });
    h.on_enemy_spawn.on(0, false, |b, enemy, (x, y)| {
        let tile = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        for i in b.ally_indices().collect::<Vec<_>>() {
            let a = &b.actors()[i];
            if a.alive && !a.hidden && a.content().get::<Gate>().is_some_and(|g| g.0 == Some(tile))
            {
                b.after_effect(GRANT_DELAY, false, move |b| give_palsy(b, i, enemy, 1));
            }
        }
    });
    h.on_damage_hit.from_kit::<Mantra>(0, false, |b, j, hit| {
        if let Some(source) = hit.source
            && let Some(c) = b.actors()[source].unit_config::<Mantra>()
            && hit.kind != DamageType::Element
            && b.actors()[j].is_enemy()
            && b.actors()[j].flag(Flag::BurstLock)
        {
            hit.multiplier *= c.burst_damage.max(1.);
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, j, hit| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Mantra>()
            .copied()
            .filter(|c| !c.field_skill && hit.is_skill())
        {
            riders(b, i, j, hit.main_damage_dealt, c);
        }
    });
    h.on_skill_open.on(0, false, |b, i, s| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Mantra>()
            .copied()
            .filter(|_| s.id == S3)
        {
            let field = b.actor_mut(i).content_mut().get_or_default::<Field>();
            field.activation += 1;
            field.grants = c.grants;
            let activation = field.activation;
            b.after_effect(GRANT_DELAY, false, move |b| {
                if b.actors()[i]
                    .content()
                    .get::<Field>()
                    .is_some_and(|f| f.activation == activation)
                {
                    grant(b, i);
                }
            });
        }
    });
    h.on_skill_tick.on_kit::<Mantra>(|b, i, s| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Mantra>()
            .copied()
            .filter(|_| s.id == S3)
        {
            sync_field(b, i, c);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Mantra>()
            .copied()
            .filter(|c| c.field_skill)
        {
            let field = b.actor_mut(i).content_mut().get_or_default::<Field>();
            field.grants = 0;
            let records = std::mem::take(&mut field.tracked);
            if b.actors()[i].is_alive() {
                flush(b, i, records, c);
            }
        }
    });
    h.on_skill_start.on(0, false, |b, user, skill| {
        if skill.cast_event_only || !b.actors()[user].is_operator() {
            return;
        }
        let tile = b.actors()[user].tile();
        for i in b.ally_indices().collect::<Vec<_>>() {
            if i != user && b.actors()[i].active && b.range_tiles_of(i).any(|p| p == tile) {
                grant(b, i);
            }
        }
    });
    h.on_before_status.on(0, false, |b, _, target, event| {
        if event.status != Status::Palsy || !b.actors()[target].is_enemy() {
            return;
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            let actor = &b.actors()[i];
            if actor.unit_config::<Mantra>().is_some_and(|c| c.field_skill && actor.active)
                && actor
                    .content()
                    .get::<Field>()
                    .is_some_and(|f| f.tracked.iter().any(|(j, _)| *j == target))
            {
                let count = event.value.filter(|n| n.is_finite()).unwrap_or(1.).max(1.) as usize;
                let room = S3_CAP.saturating_sub(palsy_of(&b.actors()[target]));
                if count > room {
                    if room > 0 {
                        event.value = Some(room as f64);
                    } else {
                        event.cancel = true;
                    }
                    overflow(b, i, target, count - room);
                }
            }
        }
    });
}
