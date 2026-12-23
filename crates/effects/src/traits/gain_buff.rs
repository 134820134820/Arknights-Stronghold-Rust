use super::*;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, hooks::Hooks};
use simcore_engine::engine::{SpGainOptions, SpSource};
use simcore_model::combat::DeathReason;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    match s(&p["key"]) {
        "act3autochess_gar_effect_attackslow_inrange" => return apply_bond_slow(ctx, effects),
        "act3autochess_gar_effect_attrbybond_inrange" => {
            if p["range_id"] != "x-5" || n(&p["use_global_range"]) != 0. {
                return false;
            }
            let bonds = s(&p["bond_id"])
                .split(',')
                .map(str::trim)
                .filter(|b| !b.is_empty())
                .map(str::to_owned)
                .collect();
            effects.add_seat_hook(LayerAura {
                unit: ctx.i,
                key: format!("gar:{}:aura", ctx.id),
                bonds,
                divisor: n(&p["denominator"]).max(1.),
                speed: n(&p["attack_speed_base"]),
                attack: n(&p["atk_base"]),
                duration: n(&p["attr_duration"]),
                triggers: 0,
            });
            return true;
        }
        "act3autochess_gar_effect_block_eprecoverspeed_inrange" => {
            if p["bond_id"] != "egirShip"
                || p["ep_type"] != "WATER"
                || n(&p["use_global_range"]) != 1.
            {
                return false;
            }
            effects.add_seat_hook(ErosionRecovery {
                rate: n(&p["ep_break_recover_speed_base"]),
                divisor: n(&p["denominator"]).max(1.),
                active: enabled(&ctx.player["bonds"]["egirShip"]["active"]),
            });
            return true;
        }
        "act3autochess_gar_effect_ex_bond_cnt" => {
            return register_layer_bonus(effects, ctx.i, ctx.id, p, false);
        }
        _ => {}
    }
    ctx.buff(
        effects,
        [("atk", "atkMul"), ("def", "defMul"), ("max_hp", "hpMul")]
            .into_iter()
            .filter(|(key, _)| n(&p[key]) > 0.0)
            .map(|(key, field)| (field.into(), json!(n(&p[key]))))
            .collect(),
    );
    true
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RespawnCut {
    value: f64,
    ratio: bool,
    in_range: bool,
    in_hand: bool,
}

#[derive(Debug)]
struct RespawnCutHook;

#[derive(Debug, Default)]
struct PendingCut(Vec<RespawnCut>);

#[derive(Debug, Default)]
struct BenchCuts {
    roster: Vec<Value>,
    pending: Vec<(Value, Vec<RespawnCut>)>,
}

impl RespawnCut {
    pub(super) fn read(p: &Value, player: &Value, effects: &mut PlayerEffects) -> Option<Self> {
        if p.is_null() {
            return None;
        }
        let cut = Self {
            value: number(&p["remaining_respawn_time"]).unwrap_or(if n(&p["is_ratio"]) == 1. {
                1.
            } else {
                0.
            }),
            ratio: n(&p["is_ratio"]) == 1.,
            in_range: n(&p["use_to_attackrange"]) == 1.,
            in_hand: n(&p["use_to_hand"]) == 1.,
        };
        if cut.in_hand && effects.seat_state.get::<BenchCuts>().is_none() {
            effects.seat_state.insert(BenchCuts {
                roster: list(&player["bench"])
                    .iter()
                    .map(|u| u["uid"].clone())
                    .filter(|uid| !uid.is_null())
                    .collect(),
                pending: Vec::new(),
            });
        }
        Some(cut)
    }

    fn apply_to_timer(self, actor: &mut Actor, now: f64) {
        if self.ratio {
            actor.scale_redeployment_delay(now, self.value);
        } else {
            actor.cut_remaining_respawn(now, self.value);
        }
    }

    pub(super) fn apply(self, b: &mut Battle, host: usize) {
        if b.effects().state.get::<RespawnCutHook>().is_none() {
            b.effects_mut().state.insert(RespawnCutHook);
            b.hooks_mut().on_death_context.on(0, false, |b, unit, _, _, _| {
                apply_pending_respawn_cut(b, unit);
            });
        }
        if self.in_range {
            let seat = b.actors()[host].field_seat();
            for target in 0..b.actors().len() {
                let actor = &b.actors()[target];
                if target != host
                    && actor.is_operator()
                    && actor.field_seat() == seat
                    && b.in_current_range(host, target)
                {
                    apply_cut(b, target, self);
                }
            }
        }
        if self.in_hand {
            let seat = b.field_slot(host);
            let Some(roster) = b
                .field_effects(seat)
                .seat_state
                .get::<BenchCuts>()
                .map(|cuts| cuts.roster.clone())
            else {
                return;
            };
            for uid in roster {
                if let Some(target) = b
                    .actors()
                    .iter()
                    .position(|a| a.is_operator() && a.field_seat() == Some(seat) && *a.uid() == uid)
                {
                    apply_cut(b, target, self);
                } else {
                    let pending = &mut b.field_effects_mut(seat).seat_state.get_or_default::<BenchCuts>().pending;
                    if let Some((_, cuts)) = pending.iter_mut().find(|(key, _)| *key == uid) {
                        cuts.push(self);
                    } else {
                        pending.push((uid, vec![self]));
                    }
                }
            }
        }
    }
}

fn apply_cut(b: &mut Battle, i: usize, cut: RespawnCut) {
    let now = b.time();
    let actor = b.actor_mut(i);
    if actor.alive {
        actor
            .content_mut()
            .get_or_default::<PendingCut>()
            .0
            .push(cut);
    } else {
        cut.apply_to_timer(actor, now);
    }
}

// Applied on the death event, after the engine sets the redeploy timer.
fn apply_pending_respawn_cut(b: &mut Battle, i: usize) {
    if !b.actors()[i].is_operator() {
        return;
    }
    let now = b.time();
    if let Some(cut) = b.actor_mut(i).content_mut().get_mut::<PendingCut>() {
        for cut in std::mem::take(&mut cut.0) {
            cut.apply_to_timer(b.actor_mut(i), now);
        }
    }
    let uid = b.actors()[i].uid().clone();
    let seat = b.field_slot(i);
    if let Some(bench) = b.field_effects_mut(seat).seat_state.get_mut::<BenchCuts>()
        && let Some(at) = bench.pending.iter().position(|(key, _)| *key == uid)
    {
        let (_, cuts) = bench.pending.remove(at);
        for cut in cuts {
            cut.apply_to_timer(b.actor_mut(i), now);
        }
    }
}

// Transfer cuts collected on the bench before the next deployment's death hooks.
pub(super) fn inherit_bench_cuts(b: &mut Battle, unit: usize) {
    let uid = b.actors()[unit].uid().clone();
    let seat = b.field_slot(unit);
    if let Some(bench) = b.field_effects_mut(seat).seat_state.get_mut::<BenchCuts>()
        && let Some(at) = bench.pending.iter().position(|(key, _)| *key == uid)
    {
        let (_, cuts) = bench.pending.remove(at);
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<PendingCut>()
            .0
            .extend(cuts);
    }
}

const CROSS: &[[i32; 2]] = &[[0, 0], [0, 1], [0, -1], [1, 0], [-1, 0]];

/// On deployment, count the carrier's relevant bond
/// layers, including inactive bonds. Each complete
/// group of denominator layers grants nearby allied
/// operators a stat bonus for attr_duration (30 s).
/// Opening units count as already present for this check.
/// Summons are excluded. Each deployment snapshots its own
/// recipients and strength. Later movement, layer gains and
/// removal of the carrier do not alter an existing grant,
/// and grants from separate deployments can overlap.
#[derive(Debug)]
struct LayerAura {
    unit: usize,
    key: String,
    bonds: Vec<String>,
    divisor: f64,
    speed: f64,
    attack: f64,
    duration: f64,
    triggers: u32,
}

fn fire_layer_aura(b: &mut Battle, seat: usize, start: usize, index: usize) {
    let effects = b.field_effects(seat);
    let Some(aura) = effects
        .seat_state
        .get::<Vec<LayerAura>>()
        .and_then(|auras| auras.get(index))
    else {
        return;
    };
    let carrier = start + aura.unit;
    let layers: f64 = aura.bonds.iter().map(|bond| effects.layers.live(bond)).sum();
    let steps = (layers / aura.divisor).floor();
    if steps <= 0. || !b.actors()[carrier].alive || b.actors()[carrier].is_hidden() {
        return;
    }
    let mut mods = Map::new();
    if aura.attack != 0. {
        mods.insert("atkPct".into(), json!(aura.attack * steps));
    }
    if aura.speed != 0. {
        mods.insert("aspd".into(), json!(aura.speed * steps));
    }
    // Each carrier contributes an independent buff. Two carriers of
    // the same garrison can therefore increase the same ally's stats.
    let key = format!("{}:{}:{}", aura.key, carrier, aura.triggers);
    let duration = if aura.duration > 0. { aura.duration } else { f64::INFINITY };
    let targets: Vec<_> = b
        .deployment_members(false)
        .filter(|&(i, _)| b.field_slot(i) == seat && b.inside_range(carrier, i, CROSS))
        .map(|(i, _)| i)
        .collect();
    if let Some(aura) = b
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<Vec<LayerAura>>()
        .and_then(|auras| auras.get_mut(index))
    {
        aura.triggers += 1;
    }
    for i in targets {
        let mut buff = Buff::new(&key, Value::Object(mods.clone()));
        buff.left = duration;
        buff.source = Some(carrier);
        b.actor_mut(i).put(buff);
    }
}

/// The auras of the carrier `unit` (absolute index), or of every carrier when `unit` is None.
fn fire_layer_auras(b: &mut Battle, unit: Option<usize>) {
    let seats: Vec<_> = b
        .player_effect_rosters()
        .enumerate()
        .filter_map(|(seat, (effects, roster))| {
            let auras = effects.seat_state.get::<Vec<LayerAura>>()?;
            let picked: Vec<_> = auras
                .iter()
                .enumerate()
                .filter(|(_, aura)| unit.is_none_or(|u| u == roster.start + aura.unit))
                .map(|(index, _)| index)
                .collect();
            Some((seat, roster.start, picked))
        })
        .collect();
    for (seat, start, picked) in seats {
        for index in picked {
            fire_layer_aura(b, seat, start, index);
        }
    }
}

#[derive(Clone, Debug)]
struct LayerBonus {
    unit: usize,
    id: String,
    amount: f64,
    /// The unit that carries the trait or grants the copy. Every granter gives its own copy.
    from: usize,
}

#[derive(Clone, Debug)]
struct FrontLayerBonus(LayerBonus);

pub(super) fn register_layer_bonus(
    effects: &mut PlayerEffects,
    unit: usize,
    id: &str,
    p: &Value,
    front: bool,
) -> bool {
    let bonus = LayerBonus {
        unit,
        id: id.into(),
        amount: n(&p["extra_cnt"]),
        from: unit,
    };
    if front {
        effects.add_seat_hook(FrontLayerBonus(bonus));
    } else {
        effects.add_seat_hook(bonus);
    }
    true
}

#[derive(Debug)]
struct ErosionRecovery {
    rate: f64,
    divisor: f64,
    active: bool,
}

/// The erosion-recovery rate each carrier's [attr] took at the start of an enemy's break, by (carrier, lock seq).
#[derive(Debug, Default)]
struct ErosionBreakRate(std::collections::HashMap<((usize, usize), u64), f64>);

#[derive(Clone, Copy, Debug)]
struct DollSp {
    unit: usize,
    amount: f64,
    doll: bool,
    harmony: bool,
}

const AROUND_EIGHT: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];

pub(super) fn register_doll_sp(
    effects: &mut PlayerEffects,
    unit: usize,
    child: &Value,
    player: &Value,
) -> bool {
    if child["range_id"] != "x-4" || child["bond_id"] != "egirShip" {
        return false;
    }
    effects.add_seat_hook(DollSp {
        unit,
        amount: n(&child["sp"]),
        doll: false,
        harmony: positive_tier(&player["bonds"]["maniShip"]) > 0,
    });
    true
}

fn doll_sp(b: &mut Battle, effect: DollSp) {
    for target in 0..b.actors().len() {
        let a = &b.actors()[target];
        let member = a.bonds.iter().any(|id| id == "egirShip")
            || (effect.harmony && a.bonds.iter().any(|id| id == "maniShip"));
        if b.field_slot(effect.unit) == b.field_slot(target)
            && a.alive
            && a.is_operator()
            && member
            && b.inside_range(effect.unit, target, AROUND_EIGHT)
        {
            b.gain_skill_points(
                target,
                effect.amount,
                SpSource::Garrison,
                SpGainOptions::default(),
            );
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct BondSlow {
    unit: usize,
    key: String,
    duration: f64,
    divisor: f64,
    speed: f64,
}

fn apply_bond_slow(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    if s(&p["range_id"]) != "x-5" || s(&p["bond_id"]) != "egirShip" {
        return false;
    }
    if positive_tier(&ctx.player["bonds"]["egirShip"]) > 0 {
        effects.add_seat_hook(DamageGarrison::Slow(BondSlow {
            unit: ctx.i,
            key: format!("gar:{}:slow", ctx.id),
            duration: n(&p["slow_duration"]),
            divisor: n(&p["denominator"]).max(1.),
            speed: n(&p["numerator"]),
        }));
    }
    true
}

impl BondSlow {
    /// Each damaging hit applies an independent
    /// movement slow. Multiply the active speed
    /// factors after the other movement bonuses.
    fn instance(&self, steps: f64) -> Buff {
        let mut buff = Buff::new(&self.key, json!({"moveMul": 1. + self.speed * steps}));
        buff.left = self.duration;
        buff.independent_limit = Some(usize::MAX);
        buff
    }
}

pub(super) fn register_slow(b: &mut Battle, rules: Vec<(usize, usize, BondSlow)>) {
    if rules.is_empty() {
        return;
    }
    b.hooks_mut().on_damage_taken.on(0, false, move |b, target, hit: &DamageEvent, amount| {
        if amount <= 0. || amount.is_nan() {
            return;
        }
        for (seat, start, slow) in &rules {
            let live = b.field_effects(*seat).layers.live("egirShip");
            let steps = (live / slow.divisor).floor();
            if steps > 0. && hit.source.into_iter().chain(hit.credit).any(|i| {
                let a = &b.actors()[i];
                b.field_slot(i) == *seat
                    && a.is_operator()
                    && a.alive
                    && !a.hidden
                    && b.inside_range(start + slow.unit, i, CROSS)
            }) {
                b.actor_mut(target).put(slow.instance(steps));
            }
        }
    });
}

fn garrison_tick(b: &mut Battle, _: f64) {
    let mut pulses = Vec::new();
    for (seat, (effects, roster)) in b.player_effect_rosters().enumerate() {
        for (index, effect) in effects.seat_hooks::<DollSp>().iter().enumerate() {
            let mut effect = *effect;
            effect.unit += roster.start;
            pulses.push((seat, index, effect));
        }
    }
    for (seat, index, effect) in pulses {
        let a = &b.actors()[effect.unit];
        let doll = a.buffs.iter().any(|buff| buff.key == "trait:substitute");
        if doll != effect.doll {
            let alive = a.alive;
            if let Some(stored) = b
                .field_effects_mut(seat)
                .seat_state
                .get_mut::<Vec<DollSp>>()
                .and_then(|effects| effects.get_mut(index))
            {
                stored.doll = doll;
            }
            if alive {
                doll_sp(b, effect);
            }
        }
    }
    // Each carrier shortens elemental recovery for the same shared
    // enemies in seat order. The reduction uses the layers when the bonus
    // first applies to the broken enemy and lasts until that break ends.
    // Each new break can therefore use a different layer count.
    let mut carriers = Vec::new();
    for (seat, (effects, _)) in b.player_effect_rosters().enumerate() {
        let hooks = effects.seat_hooks::<ErosionRecovery>();
        // The layer read (two keyed lookups) only for a seat with an active carrier; it has no side effect.
        if !hooks.iter().any(|effect| effect.active) {
            continue;
        }
        let layers = effects.layers.live("egirShip");
        for (k, effect) in hooks.iter().enumerate().filter(|(_, effect)| effect.active) {
            carriers.push(((seat, k), effect.rate * (layers / effect.divisor).floor()));
        }
    }
    for (carrier, rate_now) in carriers {
        for i in b.operator_count()..b.actors().len() {
            let enemy = b.actor_mut(i);
            if !enemy.is_enemy() || !enemy.alive {
                continue;
            }
            let Some(mut lock) = enemy
                .buffs()
                .iter()
                .find(|buff| buff.key == "erosionBurst" && buff.left.is_finite())
                .cloned()
            else {
                continue;
            };
            let rates = enemy.content_mut().get_or_default::<ErosionBreakRate>();
            let rate = *rates.0.entry((carrier, lock.seq)).or_insert(rate_now);
            let cut = simcore_engine::engine::DT * rate;
            if cut > 0. {
                lock.left -= cut;
                enemy.put(lock);
            }
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        let damage = b.player_effect_rosters().enumerate().flat_map(|(seat, (effects, roster))| {
            effects.seat_hooks::<DamageGarrison>()
                .iter()
                .cloned()
                .map(move |rule| (seat, roster.start, rule))
        }).collect();
        register_damage_garrisons(b, damage);
        b.hooks_mut().on_death_context.on(0, false, |b, i, reason, _, _| {
            if reason != DeathReason::Killed {
                return;
            }
            let Some((effects, local)) = b.owner_effects(i) else {
                return;
            };
            let pulses: Vec<_> = effects
                .seat_state
                .get::<Vec<DollSp>>()
                .into_iter()
                .flatten()
                .filter(|effect| effect.unit == local)
                .copied()
                .collect();
            for mut effect in pulses {
                effect.unit = i;
                doll_sp(b, effect);
            }
        });
    });
    h.on_effect_setup.on(0, true, |battle| {
        // A reserve can add either effect mid-battle. Keep the original listener
        // position for those fields, even if the starting team has neither.
        if battle.can_install_late_garrisons()
            || battle.player_effect_rosters().any(|(effects, _)| {
                !effects.seat_hooks::<DollSp>().is_empty()
                    || effects.seat_hooks::<ErosionRecovery>().iter().any(|e| e.active)
            })
        {
            battle.hooks_mut().on_tick.on(0, false, garrison_tick);
        }
        battle.hooks_mut().on_battle_start.on(0, false, |b| b.at_auto_chess_mode_change(|b| fire_layer_auras(b, None)));
        battle.hooks_mut().on_deploy.on(0, false, |b, unit, initial| {
            if !initial {
                fire_layer_auras(b, Some(unit));
            }
        });
    });
    h.on_effect_setup.on(0, false, |b| {
        for seat in 0..b.player_effect_rosters().count() {
            let (effects, roster) = b.player_effect_roster(seat);
            let start = roster.start;
            for FrontLayerBonus(mut bonus) in effects.seat_hooks::<FrontLayerBonus>().to_vec() {
                let giver = &b.actors()[start + bonus.unit];
                let (r, c) = giver.home_tile();
                let tile = match giver.dir.as_str() {
                    "UP" => (r + 1, c),
                    "DOWN" => (r - 1, c),
                    "LEFT" => (r, c - 1),
                    _ => (r, c + 1),
                };
                let recipient = b.deployment_members(true)
                    .find(|(i, actor)| roster.contains(i) && actor.home_tile() == tile)
                    .map(|(i, _)| i - start);
                if let Some(unit) = recipient {
                    let effects = b.field_effects_mut(seat);
                    if !effects
                        .seat_hooks::<LayerBonus>()
                        .iter()
                        .any(|it| it.unit == unit && it.id == bonus.id && it.from == bonus.from)
                    {
                        bonus.unit = unit;
                        effects.add_seat_hook(bonus);
                    }
                }
            }
        }
    });
    // Registered after the core bonds settle their opening gains.
    h.on_layer_gain
        .on(0, false, |b, _, source, reason, amount| {
            if matches!(reason, "garrison" | "item" | "temp")
                && let Some(i) = source
                && b.actors()[i].alive
            {
                let Some((effects, local)) = b.owner_effects(i) else { return };
                for bonus in effects.seat_hooks::<LayerBonus>() {
                    if bonus.unit == local {
                        *amount += bonus.amount;
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_engine::engine::{Actor, Attr};

    // 60 egir layers (3 steps of 20), ten hits within 3 s: the slows multiply, 0.97^10 ~ 0.737,
    // instead of one replaced 0.97.
    #[test]
    fn each_hit_adds_its_own_slow() {
        let slow = BondSlow {
            unit: 0,
            key: "gar:garrison_59_a:slow".into(),
            duration: 3.,
            divisor: 20.,
            speed: -0.01,
        };
        let mut enemy = Actor::default();
        for _ in 0..10 {
            enemy.put(slow.instance(3.));
        }
        assert_eq!(enemy.buffs().len(), 10);
        assert!((enemy.mul(Attr::MoveMul) - 0.97_f64.powi(10)).abs() < 1e-12);
    }
}
