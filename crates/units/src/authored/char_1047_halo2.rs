use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, StatusEvent};
use std::collections::BTreeMap;

const S1: &str = "skchr_halo2_1";
const S2: &str = "skchr_halo2_2";
const S3: &str = "skchr_halo2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const CROSS: &[[i32; 2]] = &[[1, 0], [0, -1], [0, 0], [0, 1], [-1, 0]];

#[derive(Debug)]
struct Halo {
    modeling: f64,
    cap: usize,
    full_atk: f64,
    fragile: f64,
    fragile_max: f64,
    dwell: f64,
    arcane: f64,
    sp: f64,
    slug: f64,
    base_slug: f64,
    links: usize,
    share: f64,
    radius: f64,
    pull: f64,
    link_scale: f64,
    chains: bool,
}

#[derive(Debug, Default)]
struct State {
    stacks: usize,
    /// The fragility check on each enemy (see `fragile`).
    checks: BTreeMap<usize, Check>,
    /// The enemies linked.
    locked: Vec<usize>,
    next_link: f64,
}

/// The check on an enemy: when it next looks for her aura, since when it runs, whether the fragility has
/// reached damage_scale_max.
#[derive(Clone, Copy, Debug)]
struct Check {
    next: f64,
    since: f64,
    maxed: bool,
}

/// Seconds between two talent checks.
const CHECK_EVERY: f64 = 0.1;

/// Seconds between two refreshes of the links.
const LINK_EVERY: f64 = 0.1;

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let m = &d["moduleTalents"];
    let fragile = n(t1, "halo2_t_1[weak].damage_scale", 1.);
    let mut radius = n(bb, "attack@projectile_range", 1.7);
    let mut links = n(bb, "attack@chain.max_target", 3.).max(0.) as usize;
    let base_slug = unit.profile.status.as_ref().map_or(0., |v| v.duration);
    match k.id.as_str() {
        S1 => {
            attack_bonus(k, bb);
            k.attack.enabled = true;
        }
        S2 => {
            k.kind = SkillKind::Instant;
            // S2 replaces the profession's Sluggish payload for this projectile.
            unit.profile.status = None;
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            radius = n(bb, "ability_range_radius", 2.);
            links = n(bb, "max_target", 2.).max(0.) as usize;
        }
        _ => {
            attack_bonus(k, bb);
            bat_layered(&d["skill"], &mut k.mods, bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false));
            k.range = grid(&raw["rangeGrid"]);
            links = n(bb, "attack@max_target", 1.).max(1.) as usize;
            k.max_targets = Some(links);
        }
    }
    unit.install_owned_hooks = Some(install_halo);
    unit.kit_config = Some(std::sync::Arc::new(Halo {
        modeling: n(t0, "attack_speed", 0.),
        cap: n(t0, "max_stack_cnt", 18.).max(1.) as usize,
        full_atk: n(m, "atk", 0.),
        fragile,
        fragile_max: n(t1, "halo2_t_1[weak].damage_scale_max", fragile),
        dwell: n(t1, "halo2_t_1[weak].interval", 7.),
        arcane: (n(m, "damage_scale", 1.) - 1.).max(0.),
        sp: n(m, "sp_recovery_per_sec", 0.),
        slug: if k.id == S2 {
            n(bb, "sluggish", 3.)
        } else {
            base_slug
        },
        base_slug,
        links,
        share: n(bb, "attack@atk_share", 0.),
        radius,
        pull: n(bb, "force", 0.),
        link_scale: n(bb, "atk_scale_link", n(bb, "atk_scale", 1.)),
        chains: k.id == S3,
    }));
    Ok(())
}

/// 星图测绘 (talent 2), one frame. An enemy becomes Fragile the frame her range first covers it, and
/// the Fragile is raised once, up to its maximum, after `interval` (7 s).
/// A check every 0.1 s, the first 0.1 s after the start, ends it when the enemy is no longer covered or
/// she is gone. An enemy back in range before that check keeps its Fragile and its elapsed time.
/// Several sources do not stack: the strongest counts.
fn fragile(b: &mut Battle, i: usize) -> f64 {
    let dt = b.dt();
    let a = &b.actors()[i];
    let on = a.alive && !a.hidden;
    let c = a.unit_config::<Halo>().unwrap();
    let (base, max, dwell) = (c.fragile, c.fragile_max, c.dwell);
    let now = b.time();
    let covered = if on { b.aura_enemies_in_range(i, true) } else { Vec::new() };
    let mut checks = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<State>().checks);
    let mut ended = Vec::new();
    checks.retain(|&j, check| {
        if !b.actors()[j].alive {
            return false;
        }
        // The checks slept through found nothing new.
        while on && check.next <= now - dt + 1e-9 {
            check.next += CHECK_EVERY;
        }
        if on && now + 1e-9 < check.next {
            return true;
        }
        if on && covered.contains(&j) {
            check.next += CHECK_EVERY;
            return true;
        }
        ended.push(j);
        false
    });
    for j in ended {
        b.withdraw_strongest(j, Status::Fragile.key(), i);
    }
    let grant = |b: &mut Battle, j: usize, scale: f64| {
        if scale > 1. {
            let mut event = StatusEvent::new(Status::Fragile, f64::INFINITY);
            event.value = Some(scale - 1.);
            b.apply_status(Some(i), j, event);
        }
    };
    for &j in &covered {
        if let std::collections::btree_map::Entry::Vacant(new) = checks.entry(j) {
            new.insert(Check { next: now + CHECK_EVERY, since: now, maxed: false });
            grant(b, j, base);
        }
    }
    for (&j, check) in checks.iter_mut() {
        if !check.maxed && now - check.since > dwell + 1e-9 {
            check.maxed = true;
            grant(b, j, max);
        }
    }
    // One that is inside stays so until something moves; one that left is let go at its next check.
    let next = checks
        .iter()
        .map(|(j, check)| {
            let leaves = if covered.contains(j) { ON_CHANGE } else { check.next };
            if check.maxed { leaves } else { leaves.min(check.since + dwell) }
        })
        .fold(ON_CHANGE, f64::min);
    b.actor_mut(i).content_mut().get_or_default::<State>().checks = checks;
    next
}

/// The module's arcane aura on her and the allies in the cross around her.
fn arcane(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let on = a.alive && !a.hidden;
    let arcane = a.unit_config::<Halo>().unwrap().arcane;
    if arcane > 0. {
        let all = 0..b.actors().len();
        b.lease_strongest(
            all,
            "magicArcane",
            i,
            arcane,
            |b, j| {
                let a = &b.actors()[j];
                on && a.is_operator()
                    && a.alive
                    && !a.hidden
                    && (j == i || (!a.flag(Flag::Isolated) && b.inside_range(i, j, CROSS)))
            },
            |_, _| json!({"artsDealtMul":1. + arcane}),
        );
    }
}

fn candidates(b: &Battle, prev: usize, radius: f64) -> impl Iterator<Item = (usize, f64)> + '_ {
    let (x, y) = b.actors()[prev].position();
    b.foes_overlapping_circle((x, y), radius).into_iter().filter_map(move |j| {
        let actor = &b.actors()[j];
        (j != prev && !actor.flag(Flag::Sleep)).then(|| (j, actor.body_distance(x, y)))
    })
}

/// S3's links are refreshed apart from the attack: each refresh keeps the linked enemies still in reach, then takes new
/// ones in the attack's order up to max_target; an enemy out of reach loses the link.
fn link_enemies(b: &mut Battle, i: usize) {
    let (priority, limit) = super::strike_targeting(b, i);
    let found = b.attack_candidates(i, priority);
    let next = b.time() + LINK_EVERY;
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    let (mut links, fresh): (Vec<_>, Vec<_>) = found.into_iter().partition(|j| state.locked.contains(j));
    links.extend(fresh);
    links.truncate(limit);
    state.locked = links;
    state.next_link = next;
}

/// The linked enemies the attack can reach now, in its order.
fn linked_targets(b: &Battle, i: usize) -> Vec<usize> {
    let mut found = b.attack_candidates(i, super::strike_targeting(b, i).0);
    let locked = b.actors()[i].content().get::<State>().map_or(&[][..], |s| &s.locked);
    found.retain(|j| locked.contains(j));
    found
}

fn install_halo(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let c = a.unit_config::<Halo>().unwrap();
    let s2 = a.skill_definition().is_some_and(|k| k.id == S2);
    let s1 = a.skill_definition().is_some_and(|k| k.id == S1);
    let (chains, share, sp) = (c.chains, c.share, c.sp);
    let h = b.hooks_mut();
    if chains {
        // The first refresh comes as the skill begins.
        h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                link_enemies(b, i);
            }
        });
        h.on_skill_tick.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i)
                && b.actors()[i].content().get::<State>().is_none_or(|s| b.time() + 1e-9 >= s.next_link)
            {
                link_enemies(b, i);
            }
        });
        // The attack takes only linked enemies.
        h.on_select_attack_targets.on_owned(i, 0, false, |b, i, targets| {
            if b.hook_owner() == Some(i) && b.actors()[i].active {
                *targets = linked_targets(b, i);
            }
        });
        if share > 0. {
            // Arts damage that has a source is dealt on, without one, to the other linked enemies the attack can reach
            // at that moment: a share of the hit's final attack, before resistance, whether or not the hit then lands.
            h.on_damage_before_apply.on_owned(i, 0, false, |b, j, hit, _| {
                let i = b.hook_owner().unwrap();
                let a = &b.actors()[i];
                if hit.kind != DamageType::Arts
                    || hit.source.is_none()
                    || !a.active
                    || !a.content().get::<State>().is_some_and(|s| s.locked.contains(&j))
                {
                    return;
                }
                let amount = hit.amount * a.unit_config::<Halo>().unwrap().share;
                for k in linked_targets(b, i) {
                    if k != j && b.actors()[k].alive {
                        let mut rider = DamageEvent::sourceless(DamageType::Arts, amount, None, Some(i));
                        rider.is_skill = true;
                        rider.tags = vec!["skill", "link"];
                        b.deal_damage(k, rider);
                    }
                }
            });
        }
        h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
            if b.hook_owner() == Some(i)
                && let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>()
            {
                state.locked.clear();
            }
        });
    }
    h.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .stacks = 0;
        }
    });
    h.on_status_applied
        .on_owned(i, 0, false, |b, source, _, event, _| {
            let Some(i) = source.filter(|_| event.status == Status::Sluggish) else {
                return;
            };
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = b.actor_mut(i);
            let Some(c) = a.unit_config::<Halo>().filter(|_| a.alive && !a.hidden) else {
                return;
            };
            let (cap, speed, atk) = (c.cap, c.modeling, c.full_atk);
            let state = a.content_mut().get_or_default::<State>();
            if state.stacks < cap {
                state.stacks += 1;
                let stacks = state.stacks;
                a.put(Buff::new(
                "halo2:model",
                json!({"aspd":speed * stacks as f64,"atkPct":if stacks >= cap { atk } else { 0. }}),
            ));
            }
        });
    b.hooks_mut().on_tick.when(i, 0, Watch::ANYONE, move |b, _| fragile(b, i));
    b.hold_aura_on(i, Watch::ANYONE, move |b| arcane(b, i));
    super::tier1::sp_time_bonus(b, i, sp, super::tier1::enemy_in_range);
    let h = b.hooks_mut();
    if s2 {
        h.on_before_attack
            .on_owned(i, 0, false, |b, i, targets, _, _| {
                if b.hook_owner() != Some(i) || !b.actors()[i].active {
                    return;
                }
                let mut best = None;
                for j in b.range_targets_in_index_order(i, false) {
                    if best.is_none_or(|k| b.remaining(j) > b.remaining(k) + 1e-9) {
                        best = Some(j);
                    }
                }
                if let Some(j) = best {
                    *targets = vec![j];
                }
            });
        h.on_main_attack_hit
            .on_owned(i, 20, false, |b, i, j, impact| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                if let Some(c) = a.unit_config::<Halo>()
                    && a.unit_content()
                        .and_then(|d| d.skill.as_ref())
                        .is_some_and(|k| k.id == S2)
                    && b.actors()[j].alive
                {
                    let duration = if impact.is_skill() {
                        c.slug
                    } else {
                        c.base_slug
                    };
                    if duration > 0. {
                        b.status(i, j, Status::Sluggish, duration);
                    }
                }
            });
    }
    if s1 || s2 {
        h.on_attack_hit.on_owned(i, 0, false, |b, i, j, impact| {
            if b.hook_owner() != Some(i) || !impact.is_skill() {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Halo>() else {
                return;
            };
            let (links, radius, slug, pull, scale) =
                (c.links, c.radius, c.slug, c.pull, c.link_scale);
            let skill = a.unit_content().unwrap().skill.as_ref().unwrap();
            if skill.id == S1 {
                let mut prev = j;
                for _ in 0..links {
                    let Some(k) = nearest_by_distance(candidates(b, prev, radius)) else {
                        break;
                    };
                    let mut hit =
                        DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack());
                    hit.is_attack = true;
                    hit.is_skill = true;
                    hit.tags = vec!["chain"];
                    b.deal_damage(k, hit);
                    if slug > 0. && b.actors()[k].alive {
                        b.status(i, k, Status::Sluggish, slug);
                    }
                    prev = k;
                }
            } else if skill.id == S2 {
                let at = b.actors()[j].position();
                let mut near: Vec<_> = candidates(b, j, radius).collect();
                near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                for (k, _) in near.into_iter().take(links) {
                    b.pull_enemy(k, pull, at, at, 0.3);
                    b.release_hook(i, k);
                    if b.actors()[k].alive {
                        let mut hit = DamageEvent::new(
                            Some(i),
                            DamageType::Arts,
                            b.actors()[i].attack() * scale,
                        );
                        hit.is_skill = true;
                        hit.tags = vec!["skill", "link"];
                        b.deal_damage(k, hit);
                    }
                }
            }
        });
    }
}
