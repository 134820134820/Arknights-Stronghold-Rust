use simcore_engine::engine::{Beat, Cadence, Schedule};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Attr, Battle, Buff, DamageEvent, Flag, StatusEvent, Grant};
use simcore_engine::engine::{SpGainOptions, SpSource};
const S1: &str = "skchr_svash2_1";
const S2: &str = "skchr_svash2_2";
const S3: &str = "skchr_svash2_3";
const BIRD_CHECK_INTERVAL: f64 = 0.034;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const EYES: [&str; 3] = [
    "token_10057_svash2_eagle1",
    "token_10057_svash2_eagle2",
    "token_10057_svash2_eagle3",
];
#[derive(Clone, Debug)]
struct Kit {
    eye: &'static str,
    grid: Range,
    bb: Value,
    open: Value,
    snow: Value,
    cut: f64,
    default_slash: bool,
}
#[derive(Debug, Default)]
struct Waiting {
    base: Option<f64>,
    shield: f64,
    slashes: Option<(Kit, usize)>,
}
#[derive(Clone, Copy, Debug)]
struct Co {
    unit: usize,
    seq: u32,
    cd: f64,
    next_check: Schedule,
}
#[derive(Debug)]
struct FirstSwap;

#[derive(Debug, Default)]
struct Active {
    once: bool,
    given: bool,
    co: Option<Co>,
    dp: Beat,
    reveal: [simcore_engine::engine::HitMemory; 2],
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let g = grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| vec![[0, 0], [0, 1]]);
    // 御敌的锋锐 keeps its own behaviour when a skill change selects it.
    let default_slash = sk.id == S2;
    let eye = match sk.id.as_str() {
        S1 => {
            sk.kind = instant_kind(sk.charges);
            sk.rule = SkillTrigger::SpFull;
            EYES[0]
        }
        S2 => {
            sk.kind = SkillKind::Charges;
            if !default_slash {
                sk.range = Some(g.clone());
                sk.max_targets = Some(n(bb, "max_target", 6.) as usize);
                sk.attack.enabled = true;
                sk.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            }
            EYES[1]
        }
        S3 => {
            sk.kind = SkillKind::Duration;
            sk.range = Some(g.clone());
            sk.trigger_range = Some(g.clone());
            sk.attack.enabled = true;
            sk.attack.can_hit_fly = Some(true);
            EYES[2]
        }
        _ => unreachable!(),
    };
    u.install_owned_hooks = Some(install_owner);
    u.kit_config = Some(std::sync::Arc::new(Kit {
        eye,
        grid: g,
        bb: bb.clone(),
        open: d["namedTalents"][0]["bb"].clone(),
        snow: d["namedTalents"][1]["bb"].clone(),
        cut: n(&d["moduleTalents"], "value", 0.).abs(),
        default_slash,
    }));
    u.board_token = Some(|_, u, _| {
        if !EYES.contains(&u.id.as_str()) {
            return Ok(false);
        }
        u.profile.no_attack = true;
        u.skill = None;
        u.initial_token_flags
            .after
            .push(("trait:untargetable", json!({"untargetable":true})));
        Ok(true)
    });
    Ok(())
}
fn eye_cost(a: &Actor, c: &Kit) -> f64 {
    a.summon_definition(c.eye)
        .map_or(14., |d| n(&d["stats"], "cost", 14.))
}
fn preferred(a: &Actor) -> bool {
    matches!(a.profession(), Some("WARRIOR" | "CASTER" | "SNIPER"))
}
fn waiting(b: &Battle, i: usize) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&j| {
            j != i
                && b.actors()[j].is_waiting_operator()
                && b.actors()[j].field_seat() == b.actors()[i].field_seat()
        })
        .collect()
}
fn left_of_eye(b: &Battle, j: usize, eye: f64) -> bool {
    cost(b, j) <= eye
}
fn pick(b: &Battle, waiting: &[usize], eye: f64) -> (Option<usize>, Vec<usize>) {
    let mut order = waiting.to_vec();
    order.sort_by(|&a, &z| cost(b, a).total_cmp(&cost(b, z)).then(a.cmp(&z)));
    let (left, right) = order.split_at(order.partition_point(|&a| left_of_eye(b, a, eye)));
    let nearest = right
        .iter()
        .copied()
        .find(|&a| preferred(&b.actors()[a]))
        .or(right.first().copied())
        .or_else(|| {
            left.iter()
                .copied()
                .min_by(|&a, &z| cost(b, z).total_cmp(&cost(b, a)).then(a.cmp(&z)))
        });
    (nearest, left.to_vec())
}
/// The card's cost at the moment, raises and cuts included: the deck is sorted by it, and "nearest" and "lower"
/// are places in the deck.
fn cost(b: &Battle, i: usize) -> f64 {
    b.actors()[i].redeployment_cost()
}
fn cut(b: &mut Battle, i: usize, amount: f64) {
    if amount <= 0. {
        return;
    }
    let old = b.actors()[i].base_deployment_cost();
    let a = b.actor_mut(i);
    a.content_mut()
        .get_or_default::<Waiting>()
        .base
        .get_or_insert(old);
    a.set_base_deployment_cost((old - amount).max(0.));
}
fn swap(b: &mut Battle, mut list: Vec<usize>) {
    if list.len() < 2 || list.iter().any(|&j| {
        let card = &b.actors()[j];
        card.card_base_deployment_cost() != card.raw_deployment_cost()
    }) {
        return;
    }
    list.sort_by(|&a, &z| {
        b.actors()[a]
            .redeployment_cost()
            .total_cmp(&b.actors()[z].redeployment_cost())
    });
    let (&lo, right) = list.split_first().unwrap();
    let hi = right
        .iter()
        .rev()
        .copied()
        .find(|&a| preferred(&b.actors()[a]))
        .unwrap_or(*right.last().unwrap());
    let from_left = b.actors()[lo].raw_deployment_cost();
    let from_right = b.actors()[hi].raw_deployment_cost();
    b.actor_mut(hi).set_card_cost_override(from_left);
    b.actor_mut(lo).set_card_cost_override(from_right);
}
fn fragile(b: &mut Battle, i: usize, j: usize, scale: f64, duration: f64) {
    let v = scale - 1.;
    if v > 0. && b.actors()[j].alive && b.actors()[j].is_enemy() {
        let mut e = StatusEvent::new(Status::Fragile, duration);
        e.value = Some(v);
        b.apply_status(Some(i), j, e);
    }
}
/// S2's slash around `i`. The one stored on a waiting operator uses that operator's attack but has no source:
/// its kills are nobody's. 凛御银灰's own is hers.
fn slash(b: &mut Battle, i: usize, c: &Kit, stored: bool) {
    let amount = b.actors()[i].s.atk * n(&c.bb, "atk_scale", 1.);
    for j in b
        .revealed_grid_targets(i, &c.grid)
        .into_iter()
        .take(n(&c.bb, "max_target", 6.).max(1.) as usize)
    {
        let mut e = if stored {
            DamageEvent::classified_sourceless(
                DamageType::Phys, amount, None, None,
                DamagePath::Melee,
                AttackType::Normal,
            )
        } else {
            DamageEvent::classified(
                Some(i), DamageType::Phys, amount,
                DamagePath::Melee,
                AttackType::Normal,
            )
        };
        e.is_skill = true;
        e.tags = vec!["skill", "svash2"];
        for status in [Status::Cold, Status::Reveal] {
            b.status(i, j, status, n(&c.bb, "cold", 0.));
        }
        b.deal_damage(j, e);
    }
}
fn gifted(b: &Battle, i: usize, j: usize, c: &Kit) -> bool {
    b.actors()[j].is_operator() && (i == j || left_of_eye(b, j, eye_cost(&b.actors()[i], c)))
}
fn gift(b: &mut Battle, i: usize, j: usize, c: &Kit) {
    if b.actors()[j].buff("svash2:open").is_some() {
        return;
    }
    b.gain_skill_points(
        j,
        n(&c.open, "sp", 0.),
        SpSource::Talent,
        SpGainOptions::default(),
    );
    let atk = n(&c.open, "atk", 0.);
    let mut buff = Buff::new("svash2:open", json!({"atkPct":atk}));
    buff.source = Some(i);
    b.actor_mut(j).put(buff);
}
fn co(b: &Battle, i: usize) -> Option<Co> {
    b.actors()[i]
        .content
        .get::<Active>()?
        .co
        .filter(|c| b.actors()[c.unit].alive && b.actors()[c.unit].deployment() == c.seq)
}
fn bird_target(b: &Battle, center: usize, grid: &[[i32; 2]], ally: bool) -> Option<usize> {
    let actors = b.actors();
    let origin = &actors[center];
    let mut in_range = b.side_units_in_grid(center, Some(grid), Some(true), 0, false);
    in_range.retain(|&j| actors[j].is_selectable_foe());
    let mut blocked = origin
        .blocked_enemies()
        .iter()
        .copied()
        .filter(|&j| actors[j].is_selectable_foe());
    // Check for an eligible target in range first. The emitter can then aim at a camouflaged enemy.
    if ally
        && !blocked
            .clone()
            .chain(in_range.iter().copied())
            .any(|j| !actors[j].flag(Flag::Camou))
    {
        return None;
    }
    blocked.next().or_else(|| {
        in_range.iter().copied().min_by_key(|&j| {
            // Compare target weights in 0.1-wide buckets, then use spawn order for ties.
            const LIMIT: f64 = 100_000_000.;
            let remaining = b.remaining(j).clamp(-LIMIT, LIMIT);
            let weight = (10. * (remaining - actors[j].s.taunt * LIMIT)).floor() as i64;
            (weight, j)
        })
    })
}

// Both birds use the same projectile. The emitter supplies
// the origin, while the skill owner supplies attack and damage credit.
fn fire_bird(b: &mut Battle, i: usize, unit: usize, main: usize) {
    let (x, y) = b.actors()[unit].position();
    let (tx, ty) = b.actors()[main].position();
    let caster = b.deployed_ref(i);
    b.enemy_line_projectile(unit, (tx - x, ty - y), 10., 0.3, 0.8, move |b, j, _, _| {
        let Some(i) = caster.live(b) else { return false };
        let a = &b.actors()[i];
        let c = a.unit_config::<Kit>().unwrap();
        let mut e = b.unit_attack(i).damage(
            DamageType::Phys,
            a.s.atk * n(&c.bb, "bird_atk_scale", 1.) * a.mul(Attr::AtkScaleMul),
            DamagePath::Melee,
            AttackType::Normal,
        );
        e.is_skill = true;
        let (scale, duration) = (n(&c.bb, "damage_scale", 1.), n(&c.bb, "weak[limit]", 2.));
        fragile(b, i, j, scale, duration);
        b.deal_damage(j, e);
        false
    });
}

fn strike(b: &mut Battle, i: usize, unit: usize, c: &Kit) -> bool {
    let main = bird_target(b, unit, &c.grid, true);
    let Some(main) = main else { return false };
    fire_bird(b, i, unit, main);
    true
}

fn install_owner(b: &mut Battle, owner: usize) {
    let kit = b.actors()[owner].unit_config::<Kit>().unwrap();
    let (s3, has_cut) = (kit.eye == EYES[2], kit.cut > 0.);
    let h = b.hooks_mut();
    h.on_battle_start.on_owned(owner, 0, false, |b| {
        let i = b.hook_owner().unwrap();
        let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
            return;
        };
        if b.actors()[i].alive {
            for j in 0..b.actors().len() {
                if b.actors()[j].alive
                    && b.actors()[i].field_seat() == b.actors()[j].field_seat()
                    && gifted(b, i, j, &c)
                {
                    gift(b, i, j, &c)
                }
            }
        }
    });
    h.on_deploy.on_owned(owner, 0, false, |b, j, initial| {
        if !b.actors()[j].is_operator() {
            return;
        }
        let i = b.hook_owner().unwrap();
        if b.actors()[i].field_seat() != b.actors()[j].field_seat() {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
            return;
        };
        if !initial && (i == j || b.actors()[i].alive) && gifted(b, i, j, &c) {
            gift(b, i, j, &c)
        }
    });
    h.on_death_context.on_owned(owner, 0, false, |b, j, _, _, _| {
        if !b.actors()[j].is_operator() || !b.actors()[j].redeployment_at().is_finite() {
            return;
        }
        let i = b.hook_owner().unwrap();
        if b.actors()[i].field_seat() != b.actors()[j].field_seat() {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Kit>() else {
            return;
        };
        let m = n(&c.open, "respawn_time", 1.);
        if m > 0. && m < 1. && (i == j || b.actors()[i].alive) && gifted(b, i, j, c)
            && !(0..i).any(|k| {
                let a = &b.actors()[k];
                (k == j || a.alive) && a.field_seat() == b.actors()[j].field_seat()
                    && a.unit_config::<Kit>().is_some_and(|kit| gifted(b, k, j, kit))
            })
        {
            let t = b.time();
            b.actor_mut(j).scale_redeployment_delay(t, m);
        }
    });
    let i = owner;
    let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
        return;
    };
    b.hold_timed_aura(owner, Watch::ALLIES, move |b, now| {
        let up = b.actors()[i].alive && !b.actors()[i].hidden;
        let double_at = b.actors()[i].deployed_at() + n(&c.snow, "interval", 15.);
        let doubled = b.time() - b.actors()[i].deployed_at() >= n(&c.snow, "interval", 15.) - 1e-9;
        let m = if doubled {
            2.
        } else {
            1.
        };
        let all = 0..b.actors().len();
        b.lease_strongest(
            all,
            "svash2:snow",
            i,
            Grant::ranked(m, n(&c.snow, "def", 0.) * m), // ranked by its DEF
            |b, j| {
                let a = &b.actors()[j];
                up && a.alive && a.is_operator() && super::group_tag::has_group_tag(a, "kjerag")
            },
            |_, _| {
                let mut mods = json!({});
                for (key, v) in [
                    ("defFlat", n(&c.snow, "def", 0.)),
                    ("hpRegenRatio", n(&c.snow, "hp_recovery_per_sec_by_max_hp_ratio", 0.)),
                ] {
                    if v != 0. {
                        mods[key] = json!(v * m)
                    }
                }
                mods
            },
        );
        if doubled { ON_CHANGE } else { double_at.max(now) }
    });
    let h = b.hooks_mut();
    h.on_before_status.on_owned(owner, 0, false, |b, _, j, e| {
        if e.status == Status::Freeze && b.actors()[j].buffs.iter().any(|x| x.key == "svash2:snow")
        {
            e.cancel = true
        }
    });
    if s3 {
        // Select S3 targets anew for each strike.
        h.on_select_attack_targets
            .on_owned(owner, 10, false, |b, i, targets| {
                if b.hook_owner() != Some(i) || !b.actors()[i].active {
                    return;
                }
                let Some(c) = b.actors()[i].unit_config::<Kit>().filter(|c| c.eye == EYES[2]) else { return };
                targets.clear();
                targets.extend(bird_target(b, i, &c.grid, false));
            });
        h.on_before_attack.on_owned(owner, 0, false, |b, i, _, skill, profile| {
            if skill && b.hook_owner() == Some(i) {
                profile.defer_hit = true;
            }
        });
        h.on_skill_attack_performed.on_owned(owner, 0, false, |b, i, targets| {
            if b.hook_owner() == Some(i) && let Some(&main) = targets.first() {
                fire_bird(b, i, i, main);
            }
        });
        h.on_deploy.on_owned(owner, 0, false, |b, j, initial| {
            let dt = b.dt();
            if !b.actors()[j].is_operator() {
                return;
            }
            let i = b.hook_owner().unwrap();
            if b.actors()[i].field_seat() != b.actors()[j].field_seat() {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
                return;
            };
            if !initial
                && i != j
                && b.actors()[i].alive
                && b.actors()[i].active
                && c.eye == EYES[2]
                && co(b, i).is_none()
            {
                let grant = Co {
                    unit: j,
                    seq: b.actors()[j].deployment(),
                    cd: 1.,
                    next_check: Cadence::delayed(BIRD_CHECK_INTERVAL).starting(b.time() + dt),
                };
                let a = b.actor_mut(i).content_mut().get_or_default::<Active>();
                if !(a.once && a.given) {
                    a.reveal[1] = Default::default();
                    a.co = Some(grant);
                    a.given = true;
                }
            }
        });
    }
    h.on_deploy.on_owned(owner, 0, false, |b, j, initial| {
        if !b.actors()[j].is_operator() {
            return;
        }
        let i = b.hook_owner().unwrap();
        if b.actors()[i].field_seat() != b.actors()[j].field_seat() {
            return;
        }
        if let Some(w) = b.actor_mut(j).content_mut().get_mut::<Waiting>() {
            let base = w.base.take();
            let (shield, slashes) = if initial {
                (0., None)
            } else {
                (std::mem::take(&mut w.shield), w.slashes.take())
            };
            if let Some(base) = base {
                b.actor_mut(j).set_base_deployment_cost(base);
            }
            if shield > 0. {
                let mut buff = Buff::new("svash2:barrier", Value::Null);
                buff.set_absorption(shield);
                b.actor_mut(j).put(buff);
            }
            let deployment = b.actors()[j].deployment();
            let (c, count) = slashes.unzip();
            for k in 0..count.unwrap_or(0) {
                let c = c.clone().unwrap();
                b.after_effect(1. + 0.4 * k as f64, false, move |b| {
                    if b.actors()[j].alive && b.actors()[j].deployment() == deployment {
                        slash(b, j, &c, true);
                    }
                });
            }
        }
    });
    if has_cut {
        h.on_battle_start.on_owned(owner, 0, false, |b| {
            let i = b.hook_owner().unwrap();
            let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
                return;
            };
            if b.actors()[i].deployment() > 0 {
                if let Some(j) = (0..b.actors().len())
                    .filter(|&j| {
                        j != i
                            && b.actors()[j].is_operator()
                            && b.actors()[i].field_seat() == b.actors()[j].field_seat()
                    })
                    .min_by(|&a, &z| cost(b, a).total_cmp(&cost(b, z)).then(a.cmp(&z)))
                {
                    cut(b, j, c.cut)
                }
            }
        });
    }
    h.on_skill_open.on_owned(owner, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
            return;
        };
        let list = waiting(b, i);
        if s.id == S3 {
            b.add_dp(i, n(&c.bb, "svash2_s_3[start_cost].cost", 0.));
            let first = b.content().get::<FirstSwap>().is_none();
            let a = b.actor_mut(i).content_mut().get_or_default::<Active>();
            a.once = first;
            a.given = false;
            a.dp.reset();
            a.reveal = Default::default();
            a.co = None;
            if a.once {
                b.content_mut().insert(FirstSwap);
                swap(b, list)
            }
            return;
        }
        // S2's deck effect comes at the cast's start; S1's comes when its spell lands.
        if s.id == S2 && c.default_slash {
            deck(b, i, s, &c, &list);
        }
    });
    // Both skills act when the spell lands. S1 then starts its periodic DP gain and the
    // ice deck; S2 slashes the targets it takes at that moment.
    h.on_skill_spell.on_owned(owner, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
            return;
        };
        if s.id == S1 {
            b.add_dp(i, n(&c.bb, "cost", 0.));
            let list = waiting(b, i);
            deck(b, i, s, &c, &list);
        } else if s.id == S2 && c.default_slash {
            slash(b, i, &c, false);
        }
    });
    fn deck(b: &mut Battle, i: usize, s: &SkillContent, c: &Kit, list: &[usize]) {
        let (nearest, left) = pick(b, list, eye_cost(&b.actors()[i], c));
        if let Some(j) = nearest {
            cut(
                b,
                j,
                n(
                    &c.bb,
                    if s.id == S1 {
                        "svash2_s_1[deck].cost"
                    } else {
                        "cost"
                    },
                    0.,
                ),
            );
            if s.id == S1 {
                let v = b.actors()[i].max_hp() * n(&c.bb, "svash2_s_1[deck].shield", 0.);
                b.actor_mut(j)
                    .content_mut()
                    .get_or_default::<Waiting>()
                    .shield = v;
            }
        }
        if s.id == S2 {
            for j in left {
                let w = b.actor_mut(j).content_mut().get_or_default::<Waiting>();
                let (first, count) = w.slashes.get_or_insert_with(|| (c.clone(), 0));
                *count = (*count + 1).min(n(&first.bb, "max_stack_cnt", 2.).max(1.) as usize);
            }
        }
    }
    h.on_attack_buffs
        .on_owned(owner, 0, false, |b, i, j, impact| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if !impact.is_skill() || !b.actors()[j].alive {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Kit>().cloned() else {
                return;
            };
            if c.eye == EYES[1] && !c.default_slash {
                b.status(i, j, Status::Cold, n(&c.bb, "cold", 0.));
            }
        });
    if s3 {
        h.on_skill_tick.for_unit(owner, |b, i, s| {
            if s.id != S3 {
                return;
            }
            let c = b.actors()[i].unit_config::<Kit>().unwrap().clone();
            let dt = b.dt();
            let a = b.actor_mut(i).content_mut().get_or_default::<Active>();
            let iv = n(&c.bb, "svash2_s_3[cost].interval", 2.).max(0.1);
            let mut dp = 0.;
            for _ in 0..a.dp.advance_many(dt, Cadence::delayed(iv), usize::MAX) {
                dp += n(&c.bb, "svash2_s_3[cost].cost", 1.);
            }
            if dp != 0. {
                b.add_dp(i, dp);
            }
            let mut holder = co(b, i);
            if let Some(h) = &mut holder && h.next_check.due(b.time()) {
                h.cd = (h.cd - BIRD_CHECK_INTERVAL).max(0.);
                if h.cd <= 1e-9 && strike(b, i, h.unit, &c) {
                    h.cd = b.actors()[i].attack_period();
                }
            }
            b.actor_mut(i).content_mut().get_or_default::<Active>().co = holder;
            let mut clocks = std::mem::take(
                &mut b.actor_mut(i).content_mut().get_or_default::<Active>().reveal,
            );
            for (clock, source) in clocks.iter_mut().zip(std::iter::once(i).chain(holder.map(|h| h.unit))) {
                let mut targets = b.revealed_grid_targets(source, &c.grid);
                clock.hit(b, &mut targets, 0.5);
                for j in targets {
                    b.status(i, j, Status::Reveal, 1.);
                }
            }
            b.actor_mut(i).content_mut().get_or_default::<Active>().reveal = clocks;
        });
        h.on_skill_end.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if let Some(a) = b.actor_mut(i).content_mut().get_mut::<Active>() {
                a.co = None
            }
        });
    }
}
