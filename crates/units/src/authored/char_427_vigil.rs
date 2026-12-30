use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, HealOptions, RedeployCost};

const WOLF: &str = "token_10028_vigil_wolf";
const MARK: &str = "token:pack_mark";
pub(super) const SKILLS: &[&str] = &["skchr_vigil_1", "skchr_vigil_2", "skchr_vigil_3"];

#[derive(Clone, Copy, Debug)]
enum Cast {
    Call,
    Gift(Gift),
    Dignity { interval: f64, cap: f64 },
}
#[derive(Clone, Copy, Debug)]
struct Owner {
    initial: usize,
    max: usize,
    pen: f64,
    bonus: f64,
    cost: f64,
    cast: Cast,
}
#[derive(Clone, Copy, Debug)]
struct Gift {
    scale: f64,
    dp: f64,
    /// Share of the pack's max HP it recovers as the attack lands.
    heal: f64,
}
#[derive(Clone, Copy, Debug)]
struct Pack {
    board: bool,
    initial: usize,
    max: usize,
    block: f64,
    grow: f64,
    respawn: f64,
    guard: f64,
    taunt: f64,
}
#[derive(Default, Debug)]
struct Shadows {
    count: usize,
    tactical: bool,
    returning: bool,
    /// S2's bonus for the pack, held until its attack lands: a swing already under way takes it.
    gift: Option<Gift>,
}
#[derive(Default, Debug)]
struct Field {
    pack: Option<usize>,
    elapsed: Beat,
    paid: f64,
}

// Reads the number directly before `suffix` in the description, searching after `prefix`.
fn count(text: &Value, prefix: &str, suffix: &str, default: usize) -> usize {
    let Some(text) = text.as_str() else {
        return default;
    };
    let rest = if prefix.is_empty() {
        text
    } else {
        let Some((_, rest)) = text.split_once(prefix) else {
            return default;
        };
        rest
    };
    let Some((raw, _)) = rest.split_once(suffix) else {
        return default;
    };
    let tail = raw
        .rsplit(|c: char| !c.is_ascii_digit() && !"一二两三四五".contains(c))
        .next()
        .unwrap_or("");
    match tail {
        "一" => 1,
        "二" | "两" => 2,
        "三" => 3,
        "四" => 4,
        "五" => 5,
        _ => tail.parse::<usize>().unwrap_or(default).min(64),
    }
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["talents"][0]["description"];
    let cfg = Owner {
        initial: count(talent, "初始", "只", 2),
        max: count(talent, "至多", "只", 3),
        pen: n(&d["talents"][1]["bb"], "def_penetrate_fixed", 0.),
        bonus: n(bb, "attack@vigil_s_3.atk_scale", 0.),
        cost: n(bb, "cost", 0.),
        cast: if s.id == SKILLS[0] {
            Cast::Call
        } else if s.id == SKILLS[1] {
            Cast::Gift(Gift {
                scale: n(bb, "vigil_wolf_s_2.atk_scale", 1.),
                dp: n(bb, "vigil_wolf_s_2.cost", 0.),
                heal: n(bb, "vigil_wolf_s_2.hp_ratio", 0.),
            })
        } else {
            s.attack.hits = Some(count(&d["skill"]["description"], "", "连击", 3));
            Cast::Dignity {
                interval: n(&d["skillSteps"], "interval", n(bb, "interval", 1.5)),
                cap: n(bb, "value", 0.),
            }
        },
    };
    if !matches!(cfg.cast, Cast::Dignity { .. }) {
        s.kind = SkillKind::Instant;
        s.rule = SkillTrigger::Never;
    }
    u.board_token = Some(|host, token, def| {
        if token.id != WOLF {
            return Ok(false);
        }
        let owner = host
            .kit_config
            .as_ref()
            .and_then(|c| c.downcast_ref::<Owner>())
            .ok_or("missing wolf pack leader")?;
        wolf_kit(token, def, *owner, true);
        Ok(true)
    });
    u.install_owned_hooks = Some(install_vigil);
    // S1 needs the pack on the field; S2 needs a pack that has no gift waiting.
    u.kit_trigger = Some(|b, o| {
        let Some(c) = b.actors()[o].unit_config::<Owner>() else { return false };
        pack_of(b, o).is_some_and(|w| match c.cast {
            Cast::Gift(_) => b.actors()[w].content().get::<Shadows>().is_none_or(|s| s.gift.is_none()),
            _ => true,
        })
    });
    u.kit_config = Some(std::sync::Arc::new(cfg));
    Ok(())
}

fn wolf_kit(u: &mut UnitContent, def: &Value, o: Owner, board: bool) {
    let talents = def["talents"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let leader = talents
        .iter()
        .find(|x| x["bb"]["vigil_wolf_t_1_enhance[trigger].max_stack_cnt"].is_number())
        .or(talents.first());
    let lb = &leader.unwrap_or(&Value::Null)["bb"];
    let grow = n(
        lb,
        "vigil_wolf_t_1_enhance[trigger].interval",
        n(lb, "interval", 0.),
    )
    .max(0.);
    let max = if board {
        let fallback = 1 + n(lb, "vigil_wolf_t_1_enhance[trigger].max_stack_cnt", 0.) as usize;
        count(
            &leader.unwrap_or(&Value::Null)["description"],
            "至多",
            "只",
            fallback,
        )
    } else {
        o.max
    };
    let block = n(
        lb,
        "vigil_wolf_t_1_enhance[trigger].block_cnt",
        n(lb, "block_cnt", 1.),
    );
    let guard = talents
        .iter()
        .find(|t| t["bb"][if board { "prob" } else { "damage_scale" }].is_number())
        .map_or(1., |t| n(&t["bb"], "damage_scale", 1.));
    let taunt = talents
        .iter()
        .find_map(|t| t["bb"]["taunt_level"].as_f64())
        .unwrap_or(0.);
    u.install_owned_hooks = Some(install_pack);
    u.kit_config = Some(std::sync::Arc::new(Pack {
        board,
        initial: o.initial.min(max).max(1),
        max,
        block,
        grow,
        respawn: if grow > 0. {
            grow
        } else {
            u.stats.respawn_time.max(0.)
        },
        guard,
        taunt,
    }));
}

fn shadows(b: &mut Battle, i: usize) -> &mut Shadows {
    b.actor_mut(i).content_mut().get_or_default::<Shadows>()
}
fn field(b: &mut Battle, i: usize) -> &mut Field {
    b.actor_mut(i).content_mut().get_or_default::<Field>()
}
// The wolf pack, also while it is off the field waiting to return.
fn pack_of(b: &Battle, i: usize) -> Option<usize> {
    let w = b.actors()[i].content().get::<Field>()?.pack?;
    let a = &b.actors()[w];
    (a.alive || a.content().get::<Shadows>().is_some_and(|s| s.tactical)).then_some(w)
}
fn set_shadows(b: &mut Battle, w: usize, c: Pack, count: usize) {
    shadows(b, w).count = count;
    let mut buff = Buff::new(
        if c.board {
            "wolf:shadows"
        } else {
            "token:wolves"
        },
        json!({"blockCnt":c.block * count as f64}),
    );
    buff.persist = c.board;
    b.actor_mut(w).put(buff);
}
fn add_shadow(b: &mut Battle, w: usize, c: Pack) -> bool {
    let n = shadows(b, w).count;
    if !b.actors()[w].alive || n >= c.max {
        return false;
    }
    set_shadows(b, w, c, n + 1);
    true
}
// The pack can return only while its owner lives.
fn return_now(b: &mut Battle, w: usize) -> bool {
    if !shadows(b, w).tactical
        || !b.actors()[w]
            .summon_owner()
            .is_some_and(|o| b.actors()[o].alive)
    {
        return false;
    }
    shadows(b, w).returning = true;
    let ok = b.redeploy_home(w, RedeployCost::Free);
    let s = shadows(b, w);
    s.returning = false;
    if ok {
        s.tactical = false
    }
    ok
}
// If the pack cannot return yet, try again every 0.25 s.
fn timer_return(b: &mut Battle, w: usize, seq: u32) {
    if !shadows(b, w).tactical || b.actors()[w].deployment() != seq {
        return;
    }
    if !return_now(b, w) {
        b.after_effect(0.25, false, move |b| timer_return(b, w, seq))
    }
}
// A pack that is killed, retreats or is forced out returns after `respawn` seconds while its owner lives.
fn pack_exit(b: &mut Battle, w: usize, c: Pack, reason: simcore_engine::engine::DeathReason) {
    use simcore_engine::engine::DeathReason::*;
    if !matches!(reason, Killed | Retreat | ForcedExit)
        || !b.actors()[w]
            .summon_owner()
            .is_some_and(|o| b.actors()[o].alive)
    {
        return;
    }
    b.recover_token_after(w, c.respawn);
    shadows(b, w).tactical = true;
    set_shadows(b, w, c, 0);
    let seq = b.actors()[w].deployment();
    b.after_effect(c.respawn, false, move |b| timer_return(b, w, seq));
}
fn spawn(b: &mut Battle, o: usize, c: Owner) {
    if pack_of(b, o).is_some() {
        return;
    }
    let pieces = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(w, a)| (a.summon_owner() == Some(o) && a.key() == WOLF).then_some(w))
        .collect::<Vec<_>>();
    let mut pack = pieces.iter().copied().find(|&w| b.actors()[w].alive);
    if pack.is_none() {
        pack = pieces
            .iter()
            .copied()
            .find(|&w| b.redeploy_home(w, RedeployCost::Free));
    }
    if pack.is_none() {
        let preferred = pieces
            .iter()
            .find(|&&w| !b.actors()[w].uid().is_null())
            .map(|&w| b.actors()[w].home_tile());
        if let Some(p) = b.tactical_point_with_preference(o, preferred) {
            pack = b.spawn_kit_token(o, WOLF, p, |u, def| wolf_kit(u, def, c, false));
        }
    }
    field(b, o).pack = pack;
    b.set_reinforcement(o, pack);
}
// On deployment the pack starts with its initial number of shadows, or one when it is returning.
fn pack_deploy(b: &mut Battle, w: usize, c: Pack) {
    b.switch_attack_mode(w, 1);
    let count = if shadows(b, w).returning {
        1
    } else {
        c.initial
    };
    set_shadows(b, w, c, count);
    if c.board {
        b.actor_mut(w).set_full();
        if let Some(o) = b.actors()[w].summon_owner() {
            field(b, o).pack = Some(w);
            b.set_reinforcement(o, Some(w));
        }
    }
    let seq = b.actors()[w].deployment();
    if c.grow > 0. {
        b.schedule_periodic(Cadence::delayed(c.grow), Some(w), move |b| {
            if !b.actors()[w].alive || b.actors()[w].deployment() != seq {
                return false;
            }
            add_shadow(b, w, c);
            true
        });
    }
}
fn pack_level(b: &Battle, o: usize, w: usize) -> f64 {
    if b.actors()[o].alive && b.actors()[w].alive {
        b.actors()[w].unit_config::<Pack>().map_or(0., |c| c.taunt)
    } else {
        0.
    }
}
/// 狼群 taunts the enemies it blocks for as long as it blocks them.
fn hold_marks(b: &mut Battle, o: usize) {
    let wolf = b.reinforcement(o);
    let level = wolf.map_or(0., |w| pack_level(b, o, w));
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        MARK,
        o,
        level,
        |b, j| {
            level != 0. && b.actors()[j].alive && wolf.is_some() && b.actors()[j].blocker() == wolf
        },
        |_, _| json!({"taunt":level}),
    );
}
fn cast(b: &mut Battle, o: usize, c: Owner) {
    if matches!(c.cast, Cast::Dignity { .. }) {
        let f = field(b, o);
        f.paid = 0.;
        f.elapsed.reset();
        return;
    }
    b.add_dp(o, c.cost);
    let Some(w) = pack_of(b, o) else { return };
    match c.cast {
        Cast::Call => {
            if !b.actors()[w].alive {
                return_now(b, w);
            } else if let Some(cfg) = b.actors()[w].unit_config::<Pack>().copied() {
                if !add_shadow(b, w, cfg) {
                    b.actor_mut(w).set_full();
                }
            }
        }
        Cast::Gift(gift) => shadows(b, w).gift = Some(gift),
        Cast::Dignity { .. } => {}
    }
}
// Pays `cost` DP every `iv` seconds, up to `cap` in total; at most 8 payouts per tick.
fn gain_dp(b: &mut Battle, o: usize, cost: f64, iv: f64, cap: f64) {
    let dt = b.dt();
    if iv <= 0. || cost <= 0. {
        return;
    }
    for _ in 0..field(b, o).elapsed.advance_many(dt, Cadence::delayed(iv), 8) {
        let f = field(b, o);
        if f.paid + cost > cap + 1e-9 {
            break;
        }
        f.paid += cost;
        b.add_dp(o, cost);
    }
}
fn pierces(b: &Battle, o: usize, src: usize, j: usize) -> bool {
    blocked_attack(b, o, src, j)
        || b.reinforcement(o) == Some(src) && b.actors()[j].blocker().is_some()
}
fn blocked_attack(b: &Battle, o: usize, src: usize, j: usize) -> bool {
    b.reinforcement(o)
        .is_some_and(|w| (src == o || src == w) && b.actors()[j].blocker() == Some(w))
}

fn fatal(b: &mut Battle, w: usize, outcome: &mut Fatal) {
    let c = *b.actors()[w].unit_config::<Pack>().unwrap();
    let n = shadows(b, w).count;
    if n > 1 {
        set_shadows(b, w, c, n - 1);
        b.actor_mut(w).set_full();
        *outcome = Fatal::Averted;
    }
}

fn install_vigil(b: &mut Battle, i: usize) {
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, o, _| {
        if b.hook_owner() == Some(o) {
            let c = *b.actors()[o].unit_config::<Owner>().unwrap();
            spawn(b, o, c);
        }
    });
    b.hold_block_aura_on(i, Watch::ANYONE, move |b| hold_marks(b, i));
    let h = b.hooks_mut();
    h.on_death.on_owned(i, 0, false, |b, o| {
        if b.hook_owner() == Some(o) {
            if let Some(w) = b.reinforcement(o) {
                b.withdraw_token(w);
            }
        }
    });
    h.on_damage_hit.on_owned(i, 0, false, |b, j, d| {
        let o = b.hook_owner().unwrap();
        let Some(src) = d.source else { return };
        if d.is_attack() && pierces(b, o, src, j) {
            d.def_ignore_flat += b.actors()[o].unit_config::<Owner>().unwrap().pen;
        }
    });
    h.on_damage_taken.on_owned(i, 0, false, |b, j, d, _| {
        let o = b.hook_owner().unwrap();
        let Some(src) = d.source else { return };
        if !d.is_attack()
            || !b.actors()[j].alive
            || !b.actors()[j].is_enemy()
            || !blocked_attack(b, o, src, j)
        {
            return;
        }
        let c = b.actors()[o].unit_config::<Owner>().unwrap();
        if c.bonus > 0. && b.actors()[o].active {
            let mut e =
                DamageEvent::classified(
                    Some(src), DamageType::Arts, b.actors()[o].s.atk * c.bonus,
                    if src == o { DamagePath::Ranged } else { DamagePath::Melee },
                    AttackType::Normal,
                );
            e.is_skill = true;
            e.tags = vec!["skill", "vigilBonus"];
            b.deal_damage(j, e);
        }
    });
    let cast = b.actors()[i].unit_config::<Owner>().unwrap().cast;
    let h = b.hooks_mut();
    if matches!(cast, Cast::Gift(_)) {
        h.on_damage_hit.on_owned(i, 0, false, |b, _, d| {
            let Some(w) = d.source else { return };
            if d.is_attack() && b.reinforcement(b.hook_owner().unwrap()) == Some(w) {
                if let Some(g) = b.actors()[w]
                    .content()
                    .get::<Shadows>()
                    .and_then(|s| s.gift)
                {
                    // Increase the wolf's ordinary attack strength before defence.
                    d.amount *= g.scale;
                }
            }
        });
        h.on_kill_victim.on_owned(i, 0, false, |b, killer, victim| {
            let Some(w) = killer.filter(|_| b.actors()[victim].is_enemy()) else {
                return;
            };
            let o = b.hook_owner().unwrap();
            if b.reinforcement(o) == Some(w) {
                if let Some(g) = shadows(b, w).gift.as_mut() {
                    let dp = g.dp;
                    g.dp = 0.;
                    if dp > 0. {
                        b.add_dp(o, dp);
                    }
                }
            }
        });
        h.on_attack.on_owned(i, 0, false, |b, w, _, _, _| {
            if b.reinforcement(b.hook_owner().unwrap()) == Some(w) {
                // S2 heals the pack by its max HP as the attack lands, even where healing is blocked.
                if let Some(gift) = shadows(b, w).gift.take() {
                    let options = HealOptions {
                        ignore_heal_free: true,
                        ..HealOptions::SELF
                    };
                    b.heal_with_options(w, w, b.actors()[w].max_hp() * gift.heal, options);
                }
            }
        });
    }
}

fn install_pack(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Pack>().unwrap();
    let h = b.hooks_mut();
    h.on_deploy.on_owned(i, 20, false, |b, w, _| {
        if b.hook_owner() == Some(w) {
            let c = *b.actors()[w].unit_config::<Pack>().unwrap();
            pack_deploy(b, w, c);
        }
    });
    h.on_fatal
        .on_owned(i, fatal_order::DAMAGE, false, |b, w, _, _, outcome| {
            if b.hook_owner() == Some(w) {
                fatal(b, w, outcome);
            }
        });
    h.on_death_context
        .on_owned(i, -10, false, |b, w, reason, _, _| {
            if b.hook_owner() == Some(w) {
                let c = *b.actors()[w].unit_config::<Pack>().unwrap();
                pack_exit(b, w, c, reason);
            }
        });
    h.on_death.on_owned(i, 0, false, |b, o| {
        let w = b.hook_owner().unwrap();
        if b.actors()[w].summon_owner() == Some(o) {
            shadows(b, w).tactical = false;
        }
    });
    if c.guard != 1. {
        h.on_damage_hit.to_unit(i, 0, false, |b, w, d| {
            if b.hook_owner() == Some(w)
                && d.source
                    .is_some_and(|src| b.actors()[src].blocker() == Some(w))
            {
                d.multiplier *= b.actors()[w].unit_config::<Pack>().unwrap().guard;
            }
        });
    }
    // The wolf strikes once per shadow, at least once.
    h.on_before_attack.on_owned(i, 0, false, |b, w, _, _, p| {
        if b.hook_owner() == Some(w) {
            p.hits = shadows(b, w).count.max(1);
        }
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, o, _| {
        if let Some(c) = b.actors()[o].unit_config::<Owner>().copied() {
            cast(b, o, c)
        }
    });
    h.on_skill_tick.on_kit::<Owner>(|b, o, _| {
        if let Some(Owner {
            cast: Cast::Dignity { interval, cap },
            cost,
            ..
        }) = b.actors()[o].unit_config::<Owner>().copied()
        {
            gain_dp(b, o, cost, interval, cap)
        }
    });
    // Pay out what is left of the cap when the skill ends.
    h.on_skill_end.on(0, false, |b, o, _| {
        if let Some(Owner {
            cast: Cast::Dignity { cap, .. },
            ..
        }) = b.actors()[o].unit_config::<Owner>()
        {
            let cap = *cap;
            let rest = cap - field(b, o).paid;
            if b.actors()[o].alive && rest > 1e-9 {
                b.add_dp(o, rest);
                field(b, o).paid = cap;
            }
        }
    });
}
