use super::*;
use simcore_engine::engine::{Battle, DamageEvent, hooks::Subscription};
use simcore_model::combat::{DamageType, Status};

pub(super) fn apply(i: usize, tag: &str, key: &str, p: &Value, effects: &mut PlayerEffects) {
    if key == "act2autochess_equip_acarm121_ability" {
        let speed = n(&p["attack_speed"]);
        if speed != 0.0 {
            effects.add_seat_hook(SideAspd {
                unit: i,
                key: format!("{tag}:side"),
                speed,
            });
        }
        return;
    }
    if key == "silence_attachment" {
        let duration = n(&p["silence"]);
        if duration > 0. {
            effects.add_seat_hook(Silence { unit: i, duration });
            effects.add_seat_hook(DamageRegistration(i, DamageProc::Silence(duration)));
        }
        return;
    }
    if key == "act3autochess_equip_acarm156_global_buff" {
        let regen = n(&p["hp_recovery_per_sec_by_max_hp_ratio"]);
        if regen != 0. {
            push(
                &mut effects.buffs[i],
                format!("{tag}:regen"),
                Map::from_iter([("hpRegenRatio".into(), json!(regen))]),
            );
        }
        let scale = n(&p["atk_scale"]);
        if scale > 0. {
            effects.add_seat_hook(Pegasus { unit: i, scale });
        }
        return;
    }
    if key == "act1autochess_equip_acarm079_global_buff" {
        effects.add_seat_hook(DamageRegistration(i, DamageProc::Hammer));
        let h = hammer(i, effects);
        h.ultimate += 1;
        h.steam = Some(Steam {
            burn: n(&p["damage_scale"]),
            window: n(&p["undeadable_duration"]),
            haste: n(&p["attack_speed"]),
            prob: n(&p["prob"]),
            duration: n(&p["disarmed_duration"]),
            electric: electric_params(p),
            atk: n(&p["atk_per_hammer"]),
        });
        return;
    }
    if let Some(kind) = HammerKind::read(key) {
        effects.add_seat_hook(DamageRegistration(i, DamageProc::Hammer));
        let h = hammer(i, effects);
        h.acquire(kind, p);
        if kind == HammerKind::Haste {
            let speed = h.haste * h.haste_count as f64;
            h.current_stats.0 = speed;
            if speed != 0. {
                push(
                    &mut effects.buffs[i],
                    format!("item:hammer#{}:aspd", i + 1),
                    Map::from_iter([("aspd".into(), json!(speed))]),
                );
            }
        }
        return;
    }
    let mods = stat_mods(p);
    if !mods.is_empty() {
        push(&mut effects.buffs[i], format!("{tag}:stat:{key}"), mods);
    }
}

pub(super) fn stat_mods(p: &Value) -> Map<String, Value> {
    let mut mods = modifiers(n(&p["atk"]), n(&p["def"]), n(&p["max_hp"]).max(-0.99));
    for (source, target) in [
        ("attack_speed", "aspd"),
        ("magic_resistance", "resFlat"),
        ("sp_recovery_per_sec", "spRecoveryFlat"),
        ("magic_resist_penetrate", "resIgnorePct"),
        ("taunt_level", "taunt"),
    ] {
        if n(&p[source]) != 0.0 {
            put(&mut mods, target, n(&p[source]));
        }
    }
    if n(&p["respawn_time"]) != 0.0 {
        put(
            &mut mods,
            "redeployMul",
            (1.0 + n(&p["respawn_time"])).max(0.0),
        );
    }
    mods
}

#[derive(Clone, Debug)]
struct SideAspd {
    unit: usize,
    key: String,
    speed: f64,
}

fn silence_from_summon(b: &mut Battle, target: usize, hit: &DamageEvent, _: f64) {
    let Some(unit) = hit.source else { return };
    let source = &b.actors()[unit];
    let foe = &b.actors()[target];
    if hit.kind == DamageType::Element
        || source.is_enemy()
        || !source.key().starts_with("enemy_")
        || !foe.is_enemy()
        || !foe.alive
    {
        return;
    }
    // The first active carrier grants silence once per damage instance.
    let carrier = b
        .player_effect_rosters()
        .flat_map(|(effects, roster)| {
            effects.seat_hooks::<Silence>().iter().copied()
                .map(move |item| (roster.start + item.unit, item))
        })
        .find(|(carrier, _)| *carrier != unit && b.actors()[*carrier].alive);
    if let Some((_, item)) = carrier {
        b.status(unit, target, Status::Silence, item.duration);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_roster_setup.on(0, false, |battle| name_hammers(battle, Landing::Opening));
    hooks.on_fatal.on(-99, false, hold_undying);
    hooks.on_fatal.on(-100, false, start_undying);
    hooks.on_effect_setup.on(0, true, |battle| {
        start_damage(battle, Landing::Opening);
        if may_have_item::<Pegasus>(battle) {
            battle.hooks_mut().on_damage_taken.on(0, false, pegasus);
        }
        if may_have_item::<Silence>(battle) {
            battle
                .hooks_mut()
                .on_damage_taken
                .on(0, false, silence_from_summon);
        }
        start_timers(battle, Landing::Opening);
    });
}

/// The haste buff is named by its unit's place on the field, which keeps the order of installation.
pub(super) fn name_hammers(battle: &mut Battle, landing: Landing) {
    for (unit, h) in landing.items::<Hammer>(battle, |h| h.unit) {
        if h.haste_count == 0 || h.unit == unit {
            continue;
        }
        let old_key = format!("item:hammer#{}:aspd", h.unit + 1);
        let actor = battle.actor_mut(unit);
        if let Some(mut buff) = actor
            .buffs()
            .iter()
            .find(|buff| buff.key == old_key)
            .cloned()
        {
            buff.key = format!("item:hammer#{}:aspd", unit + 1);
            actor.put(buff);
        }
    }
}

pub(super) fn start_damage(battle: &mut Battle, landing: Landing) {
    for (unit, entry) in landing.items::<DamageRegistration>(battle, |entry| entry.0) {
        entry.1.register(battle, unit);
    }
}

pub(super) fn start_timers(battle: &mut Battle, landing: Landing) {
    for (unit, _) in landing
        .items::<Hammer>(battle, |h| h.unit)
        .into_iter()
        .filter(|(_, h)| h.ultimate > 0)
    {
        battle.hold_aura(unit, move |b| refresh_hammer(b, unit));
    }
    for (unit, side) in landing.items::<SideAspd>(battle, |side| side.unit) {
        SideAspd { unit, ..side }.start(battle, &shadow::ItemScope::default());
    }
}

#[derive(Debug)]
struct HammerDamage([Subscription; 4]);

pub(super) fn register_silence(b: &mut Battle, unit: usize, duration: f64) -> Subscription {
    b.hooks_mut().on_attack.on_owned(unit, 0, false, move |b, source, targets, _, _| {
        if source == unit {
            for &target in targets {
                if b.actors()[target].is_enemy() && b.actors()[target].alive {
                    b.status(unit, target, Status::Silence, duration);
                }
            }
        }
    })
}

pub(super) fn register_hammer_damage(b: &mut Battle, unit: usize) {
    if b.actors()[unit]
        .content()
        .get::<Option<HammerDamage>>()
        .is_some_and(Option::is_some)
    {
        return;
    }
    // All hammer copies share the listeners installed on the first acquisition.
    let [burn, electrify] = [burn as fn(&mut Battle, usize, &DamageEvent, f64), electrify].map(|callback| {
        b.hooks_mut()
            .on_damage_taken
            .on_owned(unit, 0, false, move |b, target, event, amount| {
                if event.source == Some(unit) {
                    callback(b, target, event, amount);
                }
            })
    });
    let penetration = b.hooks_mut().on_damage_hit.on_owned(unit, 0, false, move |b, target, hit| {
        if hit.source == Some(unit) {
            pierce(b, target, hit);
        }
    });
    let tremble = b.hooks_mut().on_attack.on_owned(unit, 0, false, move |b, source, targets, skill, deployments| {
        if source == unit {
            tremble(b, source, targets, skill, deployments);
        }
    });
    b.actor_mut(unit).content_mut().insert(Some(HammerDamage([burn, electrify, penetration, tremble])));
}

pub(super) fn lend_side(
    battle: &mut Battle,
    unit: usize,
    tag: &str,
    p: &Value,
    scope: &shadow::ItemScope,
) {
    let speed = n(&p["attack_speed"]);
    if speed != 0. {
        SideAspd {
            unit,
            key: format!("{tag}:side"),
            speed,
        }
        .start(battle, scope);
    }
}

impl SideAspd {
    fn start(self, battle: &mut Battle, scope: &shadow::ItemScope) {
        let effect = self;
        scope.hold(battle, effect.unit, move |battle, scope| {
            let actor = &battle.actors()[effect.unit];
            let seat = actor.field_seat();
            let (r, c) = actor.tile();
            let tiles = if matches!(actor.dir.as_str(), "UP" | "DOWN") {
                [(r, c - 1), (r, c + 1)]
            } else {
                [(r - 1, c), (r + 1, c)]
            };
            let beside: Vec<_> = battle
                .deployment_members(false)
                .filter(|(_, ally)| {
                    actor.alive && ally.field_seat() == seat && tiles.contains(&ally.tile())
                })
                .map(|(i, _)| i)
                .collect();
            for &j in &beside {
                scope.track(j, &effect.key);
            }
            battle.lease_on(&beside, &effect.key, effect.unit, effect.speed, || {
                json!({"aspd": effect.speed})
            });
        });
    }
}

#[derive(Debug, Clone, Copy)]
struct Steam {
    burn: f64,
    window: f64,
    haste: f64,
    prob: f64,
    duration: f64,
    electric: Electric,
    atk: f64,
}
#[derive(Debug, Default, Clone, Copy)]
struct Electric {
    prob: f64,
    def: f64,
    res: f64,
}
fn electric_params(p: &Value) -> Electric {
    Electric {
        prob: n(&p["palsy_prob"]),
        def: n(&p["def_penetrate"]),
        res: n(&p["magic_resist_penetrate"]),
    }
}
#[derive(Default, Debug)]
struct FieldHammers {
    at: Option<f64>,
    present: [bool; 5],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum HammerKind {
    Burn,
    Undying,
    Haste,
    Tremble,
    Palsy,
}

impl HammerKind {
    pub(super) fn read(key: &str) -> Option<Self> {
        Some(match key {
            "act1autochess_equip_acarm042_global_buff" => Self::Burn,
            "act1autochess_equip_acarm043_global_buff" => Self::Undying,
            "act1autochess_equip_acarm044_global_buff" => Self::Haste,
            "act1autochess_equip_acarm045_global_buff" => Self::Tremble,
            "act3autochess_equip_acarm140_global_buff" => Self::Palsy,
            _ => return None,
        })
    }

    fn count(self, hammer: &mut Hammer) -> &mut usize {
        match self {
            Self::Burn => &mut hammer.burn_count,
            Self::Undying => &mut hammer.undying,
            Self::Haste => &mut hammer.haste_count,
            Self::Tremble => &mut hammer.tremble,
            Self::Palsy => &mut hammer.palsy,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Hammer {
    unit: usize,
    ground: bool,
    tremble: usize,
    prob: f64,
    duration: f64,
    undying: usize,
    window: f64,
    haste_count: usize,
    haste: f64,
    burn_count: usize,
    burn: f64,
    palsy: usize,
    electric: Electric,
    ultimate: usize,
    steam: Option<Steam>,
    current_stats: (f64, f64),
    initialized: [bool; 5],
    lent: [usize; 5],
    // The lock survives for its deployment only.
    lock: Option<(u32, f64)>,
}

impl Hammer {
    fn acquire(&mut self, kind: HammerKind, p: &Value) {
        if !std::mem::replace(&mut self.initialized[kind as usize], true) {
            match kind {
                HammerKind::Burn => self.burn = n(&p["damage_scale"]),
                HammerKind::Undying => {
                    self.window = number(&p["undeadable_duration"]).unwrap_or(8.)
                }
                HammerKind::Haste => self.haste = n(&p["attack_speed"]),
                HammerKind::Tremble => {
                    self.prob = n(&p["prob"]);
                    self.duration = number(&p["disarmed_duration"]).unwrap_or(2.);
                }
                HammerKind::Palsy => self.electric = electric_params(p),
            }
        }
        *kind.count(self) += 1;
    }
}

pub(super) fn lend_hammer(
    b: &mut Battle,
    unit: usize,
    kind: HammerKind,
    p: &Value,
    scope: &shadow::ItemScope,
) {
    let ground = b.actors()[unit].unit_content().is_some_and(|op| {
        op.deployment_position == Some(simcore_model::unit_content::DeploymentPosition::Melee)
    });
    let Some((_, local)) = b.owner_effects(unit) else {
        return;
    };
    let seat = b.field_slot(unit);
    let h = hammer(local, b.field_effects_mut(seat));
    h.ground = ground;
    h.acquire(kind, p);
    h.lent[kind as usize] += 1;
    register_hammer_damage(b, unit);
    refresh_hammer(b, unit);
    scope.on_dispose(move |b| {
        let h = hammer(local, b.field_effects_mut(seat));
        h.lent[kind as usize] -= 1;
        *kind.count(h) -= 1;
        if h.ultimate + h.burn_count + h.undying + h.haste_count + h.tremble + h.palsy == 0
            && let Some(HammerDamage(listeners)) = b
                .actor_mut(unit)
                .content_mut()
                .get_mut::<Option<HammerDamage>>()
                .and_then(Option::take)
        {
            for listener in listeners {
                listener.remove();
            }
        }
        // An already-started undying window belongs to the deployment, even after its lender expires.
        refresh_hammer(b, unit);
    });
}

pub(super) fn lend_ultimate_hammer(
    b: &mut Battle,
    unit: usize,
    _: &str,
    p: &Value,
    scope: &shadow::ItemScope,
) {
    let ground = b.actors()[unit].unit_content().is_some_and(|op| {
        op.deployment_position == Some(simcore_model::unit_content::DeploymentPosition::Melee)
    });
    let Some((_, local)) = b.owner_effects(unit) else {
        return;
    };
    let seat = b.field_slot(unit);
    let h = hammer(local, b.field_effects_mut(seat));
    h.ground = ground;
    let prev_steam = h.steam;
    h.ultimate += 1;
    h.steam = Some(Steam {
        burn: n(&p["damage_scale"]),
        window: n(&p["undeadable_duration"]),
        haste: n(&p["attack_speed"]),
        prob: n(&p["prob"]),
        duration: n(&p["disarmed_duration"]),
        electric: electric_params(p),
        atk: n(&p["atk_per_hammer"]),
    });
    register_hammer_damage(b, unit);
    refresh_hammer(b, unit);
    scope.hold(b, unit, move |b, _| refresh_hammer(b, unit));
    scope.on_dispose(move |b| {
        let h = hammer(local, b.field_effects_mut(seat));
        h.ultimate = h.ultimate.saturating_sub(1);
        if h.ultimate == 0 {
            h.steam = prev_steam;
        }
        if h.ultimate + h.burn_count + h.undying + h.haste_count + h.tremble + h.palsy == 0
            && let Some(HammerDamage(listeners)) = b
                .actor_mut(unit)
                .content_mut()
                .get_mut::<Option<HammerDamage>>()
                .and_then(Option::take)
        {
            for listener in listeners {
                listener.remove();
            }
        }
        refresh_hammer(b, unit);
    });
}

fn hammers(effects: &PlayerEffects) -> &[Hammer] {
    effects
        .seat_state
        .get::<Vec<Hammer>>()
        .map_or(&[], Vec::as_slice)
}

fn hammer(i: usize, effects: &mut PlayerEffects) -> &mut Hammer {
    let hammers = effects.seat_state.get_or_default::<Vec<Hammer>>();
    if let Some(index) = hammers.iter().position(|h| h.unit == i) {
        return &mut hammers[index];
    }
    hammers.push(Hammer {
        unit: i,
        ..Hammer::default()
    });
    hammers.last_mut().unwrap()
}

pub(super) fn mark_ground(i: usize, effects: &mut PlayerEffects) {
    hammer(i, effects).ground = true;
}

fn field_hammers(b: &mut Battle, seat: usize) -> [bool; 5] {
    let now = b.time();
    if let Some(c) = b.field_effects(seat).seat_state.get::<FieldHammers>()
        && c.at.is_some_and(|at| now - at < 0.5 - 1e-9)
    {
        return c.present;
    }
    let mut present = [false; 5];
    let (effects, roster) = b.player_effect_rosters().nth(seat).unwrap();
    for h in hammers(effects) {
        let unit = &b.actors()[roster.start + h.unit];
        if !unit.is_alive() {
            continue;
        }
        for (p, count) in
            present
                .iter_mut()
                .zip([h.burn_count, h.undying, h.haste_count, h.tremble, h.palsy])
        {
            *p |= count > 0;
        }
    }
    b.field_effects_mut(seat).seat_state.insert(FieldHammers {
        at: Some(now),
        present,
    });
    present
}
fn effective(b: &mut Battle, i: usize) -> Option<Hammer> {
    let (effects, local) = b.owner_effects(i)?;
    let mut h = *hammers(effects).iter().find(|h| h.unit == local)?;
    if let Some(s) = h.steam {
        let [burn, undying, haste, tremble, palsy] = field_hammers(b, b.field_slot(i));
        if burn && h.burn_count == 0 {
            h.burn_count = 1;
            if !h.initialized[HammerKind::Burn as usize] {
                h.burn = s.burn;
            }
        }
        if undying && h.undying == 0 {
            h.undying = 1;
            if !h.initialized[HammerKind::Undying as usize] {
                h.window = s.window;
            }
        }
        if haste && h.haste_count == 0 {
            h.haste_count = 1;
            if !h.initialized[HammerKind::Haste as usize] {
                h.haste = s.haste;
            }
        }
        if tremble && h.tremble == 0 {
            h.tremble = 1;
            if !h.initialized[HammerKind::Tremble as usize] {
                h.prob = s.prob;
                h.duration = s.duration;
            }
        }
        if palsy && h.palsy == 0 {
            h.palsy = 1;
            if !h.initialized[HammerKind::Palsy as usize] {
                h.electric = s.electric;
            }
        }
    }
    Some(h)
}
/// Each ultimate hammer grants atk_per_hammer times one plus the number of
/// distinct special hammer kinds the player holds. The ultimate hammer counts
/// its own kind. Each carried ultimate hammer grants its bonus independently.
fn ultimate_atk(per_hammer: f64, kinds: usize, ultimates: usize) -> f64 {
    per_hammer * (kinds + 1) as f64 * ultimates as f64
}

fn refresh_hammer(b: &mut Battle, i: usize) {
    let Some(h) = effective(b, i) else {
        return;
    };
    let atk = if let Some(steam) = h.steam.filter(|_| b.actors()[i].alive) {
        let count = field_hammers(b, b.field_slot(i))
            .into_iter()
            .filter(|v| *v)
            .count();
        ultimate_atk(steam.atk, count, h.ultimate)
    } else {
        0.
    };
    let speed = h.haste * h.haste_count as f64;
    if h.current_stats == (speed, atk) {
        return;
    }
    let local = h.unit;
    let seat = b.field_slot(i);
    hammer(local, b.field_effects_mut(seat)).current_stats = (speed, atk);
    let key = format!("item:hammer#{}:aspd", i + 1);
    if speed == 0. && atk == 0. {
        b.actor_mut(i).remove(&key);
    } else {
        let mut mods = modifiers(atk, 0., 0.);
        if speed != 0. {
            put(&mut mods, "aspd", speed);
        }
        let mut buff = simcore_engine::engine::Buff::new(&key, Value::Object(mods));
        buff.persist = true;
        b.actor_mut(i).put(buff);
    }
}
fn electrify(b: &mut Battle, j: usize, d: &DamageEvent, amount: f64) {
    let Some(i) = d.source else {
        return;
    };
    if amount <= 0.
        || d.kind == DamageType::Element
        || d.tags.contains(&"item")
        || d.tags.contains(&"hpLoss")
        || !b.actors()[j].is_enemy()
        || !b.actors()[j].alive
    {
        return;
    }
    let Some(h) = effective(b, i) else {
        return;
    };
    let p = (h.electric.prob * h.palsy as f64).min(1.);
    if p > 0. && (p >= 1. || b.rng_draw() < p) {
        b.apply_palsy(Some(i), j, 1);
    }
}
fn pierce(b: &mut Battle, j: usize, d: &mut DamageEvent) {
    let Some(i) = d.source else {
        return;
    };
    if d.kind == DamageType::Element
        || d.tags.contains(&"item")
        || d.calculation != simcore_engine::engine::Calculation::Base
        || !b.actors()[j].buffs.iter().any(|v| v.key == "palsy")
    {
        return;
    }
    let Some(h) = effective(b, i).filter(|h| h.palsy > 0) else {
        return;
    };
    if h.electric.def != 0. {
        d.def_ignore_pct = (d.def_ignore_pct + h.electric.def).min(1.);
    }
    if h.electric.res != 0. {
        d.res_ignore_pct = (d.res_ignore_pct + h.electric.res).min(1.);
    }
}

fn tremble(
    battle: &mut Battle,
    unit: usize,
    targets: &[usize],
    _: bool,
    _: Option<&[(usize, u32)]>,
) {
    let Some(hammer) = effective(battle, unit).filter(|h| h.ground && h.tremble > 0) else {
        return;
    };
    let prob = (hammer.prob * hammer.tremble as f64).min(1.0);
    let duration = hammer.duration;
    for &target in targets {
        let actor = &battle.actors()[target];
        if actor.is_enemy()
            && actor.alive
            && prob > 0.0
            && (prob >= 1.0 || battle.rng_draw() < prob)
        {
            battle.status(unit, target, Status::Tremble, duration);
        }
    }
}

fn hold_undying(battle: &mut Battle, unit: usize, _: &DamageEvent, _: f64, prevented: &mut bool) {
    let deployment = battle.actors()[unit].deployment();
    let now = battle.time();
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    if hammers(effects).iter().any(|h| {
        h.unit == local
            && h.lock
                .is_some_and(|(seq, until)| seq == deployment && now < until)
    }) {
        *prevented = true;
    }
}

fn start_undying(battle: &mut Battle, unit: usize, _: &DamageEvent, _: f64, prevented: &mut bool) {
    if *prevented {
        return;
    }
    let deployment = battle.actors()[unit].deployment();
    let now = battle.time();
    let Some(grant) = effective(battle, unit).filter(|h| h.undying > 0) else {
        return;
    };
    let seat = battle.field_slot(unit);
    let h = hammer(grant.unit, battle.field_effects_mut(seat));
    if h.lock.is_some_and(|(seq, _)| seq == deployment) {
        return;
    }
    // Several copies all answer the same fatal hit, and their identical
    // survival windows run concurrently, so one lock stands for all.
    h.lock = Some((deployment, now + grant.window));
    *prevented = true;
}

fn burn(battle: &mut Battle, target: usize, damage: &DamageEvent, amount: f64) {
    let Some(unit) = damage.source else { return };
    let actor = &battle.actors()[target];
    if damage.kind != DamageType::Arts
        || amount <= 0.0
        || damage.tags.contains(&"item")
        || !actor.is_enemy()
        || actor.current_hp() <= 0.0
    {
        return;
    }
    let Some(hammer) = effective(battle, unit).filter(|h| h.burn_count > 0) else {
        return;
    };
    let mut event = DamageEvent::new(
        Some(unit),
        DamageType::Element,
        amount * hammer.burn * hammer.burn_count as f64,
    );
    event.element = Some("burn");
    event.tags = vec!["item", "item:hammer_burn"];
    battle.deal_damage(target, event);
}

#[derive(Clone, Copy, Debug)]
struct Pegasus {
    unit: usize,
    scale: f64,
}

fn pegasus(b: &mut Battle, target: usize, hit: &DamageEvent, amount: f64) {
    let Some(unit) = hit.source else { return };
    if hit.kind == DamageType::Element
        || hit.tags.contains(&"item")
        // Extra damage (bond riders, module riders) does not trigger it.
        || hit.attack_type == simcore_engine::engine::AttackType::Addition
        || hit.tags.contains(&"hpLoss")
        || amount <= 0.
        || !b.actors()[target].is_enemy()
        || !b.actors()[target].alive
    {
        return;
    }
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let items = effects.seat_hooks::<Pegasus>().to_vec();
    for item in items.into_iter().filter(|item| item.unit == local) {
        if b.actors()[target].current_hp() > 0. {
            // The attack the hit was dealt with, its attack scale included.
            let amount = hit.amount * item.scale;
            let mut event = DamageEvent::sourceless(DamageType::True, amount, None, Some(unit));
            // This item deals additional true damage. Arcane, Kazimierz, Iberia and
            // Yan effects that exclude additional damage do not trigger from it.
            event.attack_type = simcore_engine::engine::AttackType::Addition;
            event.tags.extend(["item", "item:pegasus", "addition"]);
            b.deal_damage(target, event);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Silence {
    unit: usize,
    duration: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    // The ultimate hammer counts itself, so it alone already gives +20% ATK.
    #[test]
    fn ultimate_hammer_counts_itself() {
        assert!((ultimate_atk(0.2, 0, 1) - 0.2).abs() < 1e-12);
        assert!((ultimate_atk(0.2, 2, 1) - 0.6).abs() < 1e-12);
        assert!((ultimate_atk(0.2, 5, 1) - 1.2).abs() < 1e-12);
        assert_eq!(ultimate_atk(0.2, 3, 0), 0.);
    }
}
