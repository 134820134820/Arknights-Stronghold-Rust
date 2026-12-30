use super::*;
use simcore_engine::engine::{AttackType, NO_COMBAT, Payload, StatusEvent};

// Losing control during an attack interrupts it even if control returns before the attack event.
// Silence is checked when the enemy chooses its skill.
#[derive(Debug)]
struct AttackInterruptedAt(f64);

pub(super) fn observe_attack_state(actor: &mut Actor, now: f64) -> bool {
    let can_act = actor.can_cast_enemy_skill(now, false) && !actor.flag(Flag::Unbalanced);
    if !can_act {
        actor.content_mut().insert(AttackInterruptedAt(now));
    }
    can_act
}

pub(super) fn attack_event_pending(actor: &Actor, now: f64, started: f64) -> bool {
    actor.can_cast_enemy_skill(now, false)
        && !actor.flag(Flag::Unbalanced)
        && actor
            .content()
            .get::<AttackInterruptedAt>()
            .is_none_or(|last| last.0 < started)
}

/// Consume up to `amount` Arts damage and pass the remainder on to the next shield.
pub(super) fn arts_shield(key: &'static str, mods: Value, amount: f64) -> Buff {
    let mut shield = Buff::new(key, mods);
    shield.persist = true;
    shield.set_absorption(amount);
    shield.injury.shield_types = Some(&[DamageType::Arts]);
    shield.injury.scripted_barrier = true;
    shield
}

#[derive(Debug, Default)]
pub(super) struct AttackClip {
    elapsed: f64,
}

impl AttackClip {
    // Returns whether this tick crosses the attack event and whether the ability has finished
    // (including by interruption).
    pub(super) fn advance(
        &mut self,
        dt: f64,
        can_continue: bool,
        event: f64,
        end: f64,
    ) -> (bool, bool) {
        if !can_continue {
            return (false, true);
        }
        let before = self.elapsed;
        self.elapsed += dt;
        let event = event - 1e-6;
        (
            before < event && self.elapsed >= event,
            self.elapsed >= end - 1e-6,
        )
    }
}

#[cfg(test)]
mod attack_clip_tests {
    use super::*;

    #[test]
    fn interrupting_the_mech_or_eel_clip_loses_only_attacks_that_have_not_fired() {
        for (attack, end) in [(2., 104. / 30.), (73. / 30., 88. / 30.)] {
            let mut cast = AttackClip::default();
            assert_eq!(
                cast.advance(attack - CLIP_FRAME, true, attack, end),
                (false, false)
            );
            assert_eq!(cast.advance(CLIP_FRAME, false, attack, end), (false, true));

            let mut cast = AttackClip::default();
            assert_eq!(cast.advance(attack, true, attack, end), (true, false));
            assert_eq!(cast.advance(CLIP_FRAME, true, attack, end), (false, false));
            assert_eq!(cast.advance(CLIP_FRAME, false, attack, end), (false, true));

            let mut cast = AttackClip::default();
            assert_eq!(cast.advance(end, true, attack, end), (true, true));
        }
    }
}

/// Every operator the enemy can target, the highest taunt first, then the latest deployed.
pub(super) fn most_hated(battle: &Battle, source: usize) -> Vec<usize> {
    let mut targets: Vec<_> = (0..battle.actors().len())
        .filter(|&target| battle.enemy_can_target(source, target, true))
        .collect();
    battle.sort_enemy_attack_targets(source, &mut targets);
    targets
}

/// Highest taunt first, then latest deployment.
pub(super) fn by_hatred_alone(battle: &Battle, targets: &mut [usize]) {
    let hatred = |j: usize| battle.actors()[j].enemy_target_priority();
    targets.sort_by(|&p, &q| hatred(q).0.total_cmp(&hatred(p).0).then(hatred(q).1.cmp(&hatred(p).1)));
}

/// Compare squared distances in steps of 0.1.
pub(super) fn nearest(battle: &Battle, source: usize, targets: impl IntoIterator<Item = usize>) -> Option<usize> {
    let (x, y) = battle.actors()[source].position();
    targets.into_iter().min_by_key(|&j| {
        let (tx, ty) = battle.actors()[j].position();
        ((((tx - x).powi(2) + (ty - y).powi(2)) * 10.).floor() as i64, j)
    })
}

pub(super) fn ally_centres_in_circle(
    battle: &Battle,
    source: usize,
    x: f64,
    y: f64,
    radius: f64,
) -> impl Iterator<Item = usize> + '_ {
    (0..battle.actors().len()).filter(move |&j| {
        battle.actors()[j].centre_in_circle(x, y, radius) && battle.enemy_area_selectable(source, j)
    })
}

pub(super) fn area_allies(
    battle: &Battle,
    source: impl Into<Option<usize>>,
    x: f64,
    y: f64,
    radius: f64,
) -> impl Iterator<Item = usize> + '_ {
    let source = source.into();
    (0..battle.actors().len()).filter(move |&target| {
        let actor = &battle.actors()[target];
        actor.overlaps_circle(x, y, radius)
            && source.map_or_else(
                || actor.is_ally_aura_target(),
                |i| battle.enemy_area_selectable(i, target),
            )
    })
}

pub(super) fn circle_aura(battle: &mut Battle, source: usize, name: &'static str, on: bool, radius: f64) -> Vec<usize> {
    let (x, y) = battle.actors()[source].position();
    battle.aura_members(
        source,
        name,
        |b, j| {
            let a = &b.actors()[j];
            on && a.is_default_ally() && a.is_alive() && !a.is_hidden() && a.overlaps_circle(x, y, radius)
        },
        |b, j| !b.actors()[j].is_target_free(),
    )
}

/// Multiply by a nonnegative final factor directly. For a
/// negative adjustment, multiply by one plus that value.
pub(super) fn final_scaler(v: f64) -> f64 {
    if v >= 0. { v } else { 1. + v }
}

/// Target of a 直击 shot. Candidates are allies on the owner's tile row or column, across the whole map,
/// whose offset (owner minus candidate) lies within [-0.5, 0.5] on x or within [-0.5, 0.1] on y. The
/// highest taunt wins, then the latest deployed.
pub(super) fn cross_target(b: &Battle, i: usize) -> Option<usize> {
    let owner = &b.actors()[i];
    let (x, y) = owner.position();
    let (row, col) = owner.tile();
    (0..b.actors().len())
        .filter(|&j| {
            let target = &b.actors()[j];
            let (target_row, target_col) = target.tile();
            let (tx, ty) = target.position();
            b.enemy_can_target(i, j, true)
                && (target_row == row || target_col == col)
                && ((-0.5..=0.5).contains(&(x - tx)) || (-0.5..=0.1).contains(&(y - ty)))
        })
        .max_by(|&p, &q| {
            let (a, c) = (
                b.actors()[p].enemy_target_priority(),
                b.actors()[q].enemy_target_priority(),
            );
            a.0.total_cmp(&c.0).then(a.1.cmp(&c.1))
        })
}

/// Enemies tied at the same priority keep their arrival order.
pub(super) fn by_hatred(b: &Battle, p: usize, q: usize) -> std::cmp::Ordering {
    let step = |j| (-b.enemy_hatred(j) * 10.).floor();
    step(p).total_cmp(&step(q)).then(p.cmp(&q))
}

/// The flight direction of a 直击 shot from the owner at the target `cross_target` chose: each axis's offset
/// rounded to whole tiles, then its sign.
pub(super) fn cross_direction(b: &Battle, i: usize, target: usize) -> (i32, i32) {
    let direction = |delta: f64| ((delta + 0.5).floor() as i32).signum();
    let (x, y) = b.actors()[i].position();
    let (tx, ty) = b.actors()[target].position();
    (direction(tx - x), direction(ty - y))
}

/// 脆弱 for `duration`: the target takes `scale` times damage. A unit holds one, the strongest.
pub(super) fn expose(battle: &mut Battle, source: usize, target: usize, duration: f64, scale: f64) {
    let mut event = StatusEvent::new(Status::Fragile, duration);
    event.value = Some(scale - 1.);
    battle.apply_status(Some(source), target, event);
}

pub(super) fn hurt(
    battle: &mut Battle,
    source: Option<usize>,
    target: usize,
    amount: f64,
    kind: DamageType,
    path: DamagePath,
    attack_type: AttackType,
) {
    ability_hit(battle, source, target, amount, kind, path, attack_type, &[]);
}

/// Contact with the bolt or bomb deals ranged ability
/// damage. Melee-only defenses do not intercept it.
pub(super) fn missile(
    b: &mut Battle,
    shot: Payload,
    target: usize,
    scale: f64,
    kind: DamageType,
) {
    let hit = shot.hit(b, kind, shot.attack(b) * scale, DamagePath::Ranged, AttackType::Normal);
    deliver(b, target, hit, &[]);
}

pub(super) fn projectile_hit(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    kind: DamageType,
) {
    ranged_hit(battle, source, target, amount, kind, &[]);
}

pub(super) fn ranged_hit(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    kind: DamageType,
    tags: &[&'static str],
) {
    ability_hit(battle, Some(source), target, amount, kind, DamagePath::Ranged, AttackType::Normal, tags);
}

pub(super) fn shell_hit(b: &mut Battle, shot: Landing, j: usize, kind: DamageType, ty: AttackType) {
    let mut hit = shot.area_effect(b, kind, DamagePath::Ranged, ty);
    if hit.amount > 0. && b.actors()[j].is_alive() {
        hit.off_target = ty == AttackType::Splash;
        hit.tags = vec!["enemyAbility", "splash"];
        b.deal_damage(j, hit);
    }
}

pub(super) fn ranged_splash(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    kind: DamageType,
    tag: &'static str,
) {
    let mut hit = DamageEvent::classified(Some(source), kind, amount, DamagePath::Ranged, AttackType::Splash);
    hit.off_target = true;
    deliver(battle, target, hit, &[tag]);
}

pub(super) fn bomb(b: &mut Battle, shot: Payload, target: usize, scale: f64, tag: &'static str) {
    let mut hit = shot.hit(b, DamageType::Phys, shot.attack(b) * scale, DamagePath::Ranged, AttackType::Splash);
    hit.off_target = true;
    deliver(b, target, hit, &[tag]);
}

#[allow(clippy::too_many_arguments)]
fn ability_hit(
    battle: &mut Battle,
    source: Option<usize>,
    target: usize,
    amount: f64,
    kind: DamageType,
    path: DamagePath,
    attack_type: AttackType,
    tags: &[&'static str],
) {
    let hit = DamageEvent::classified(source, kind, amount, path, attack_type);
    deliver(battle, target, hit, tags);
}

pub(super) fn deliver(battle: &mut Battle, target: usize, mut hit: DamageEvent, tags: &[&'static str]) {
    if hit.amount <= 0. || !battle.actors()[target].is_alive() {
        return;
    }
    hit.is_skill = true;
    hit.tags.push("enemyAbility");
    hit.tags.extend_from_slice(tags);
    battle.deal_damage(target, hit);
}

pub(super) fn unblockable(actor: &mut Actor) {
    let mut buff = Buff::new(NO_COMBAT, Value::Null);
    buff.persist = true;
    buff.flags = json!({"unblockable": true});
    actor.put(buff);
}

// A buff held only while HP is under the threshold: healing above it removes the buff at once,
// and it can trigger again.
pub(super) fn low_hp_buff(
    b: &mut Battle,
    i: usize,
    threshold: f64,
    stat: &'static str,
    value: f64,
) {
    const KEY: &str = "ab:lowhp";
    b.hooks_mut().on_hp_tick(i, move |b, i, ratio| {
        let actor = b.actor_mut(i);
        let held = actor.buffs().iter().any(|buff| buff.key == KEY);
        let active = ratio <= threshold + 1e-9;
        if active && !held {
            let mut buff = Buff::new(KEY, json!({(stat): value}));
            buff.persist = true;
            actor.put(buff);
        } else if !active && held {
            actor.remove(KEY);
        }
    });
}

/// Mode 1 at or below `threshold` of its life, mode 0 above.
pub(super) fn low_hp_mode(b: &mut Battle, i: usize, threshold: f64) {
    b.hooks_mut().on_hp_tick(i, move |b, i, ratio| {
        switch_mode(b.actor_mut(i), usize::from(ratio <= threshold + 1e-9));
    });
}

pub(super) fn elem(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    element: &'static str,
) {
    apply_elem(battle, source, target, amount, element, false);
}

pub(super) fn elem_ignoring_select(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    element: &'static str,
) {
    apply_elem(battle, source, target, amount, element, true);
}

fn apply_elem(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    element: &'static str,
    ignore_select: bool,
) {
    let mut damage = DamageEvent::classified(
        Some(source), DamageType::Element, amount,
        DamagePath::NotApplicable,
        AttackType::None,
    );
    damage.ignore_select = ignore_select;
    element_hit(battle, target, damage, element);
}

pub(super) fn element_hit(battle: &mut Battle, target: usize, mut damage: DamageEvent, element: &'static str) {
    if !(damage.amount > 0.) || !battle.actors()[target].is_alive() {
        return;
    }
    damage.element = Some(element);
    damage.tags.push("enemyAbility");
    battle.deal_damage(target, damage);
}

// Clamp raw attack speed to at least 20 before
// adding bonuses. A raw speed of zero with an
// 80-point bonus therefore reaches 100.
const ASPD_MIN: f64 = 20.; // Lower bound for base attack speed.
pub(super) fn aspd_floor(actor: &mut Actor, raw_zero_aspd: bool, extra_aspd: f64) {
    if !raw_zero_aspd {
        return;
    }
    let Some(def) = actor.enemy_definition() else {
        return;
    };
    let base = def.aspd;
    let extra = num(&actor.spawn_input()["mods"], "aspdAdd", 0.);
    let mut buff = Buff::new(
        "boss:aspd",
        json!({"aspd": (ASPD_MIN + extra + extra_aspd).max(ASPD_MIN) - base}),
    );
    buff.persist = true;
    actor.put(buff);
}

// For tokens whose HP is a number of hits: rounds it to a whole count of at least 1.
// `supply_exempt` undoes the supply HP multiplier.
pub(super) fn set_token_hits(a: &mut Actor, supply_exempt: bool) {
    let scale = num(&a.spawn_input()["mods"], "supplyHpMul", 1.);
    let hp = if supply_exempt && scale > 0. {
        a.base_hp() / scale
    } else {
        a.base_hp()
    };
    a.set_base_hp(hp.round().max(1.));
    a.set_full();
    let mut hits = Buff::new("ab:hitCount", Value::Null);
    hits.flags = json!({"hitCount":true});
    hits.persist = true;
    a.put(hits);
}

// Keeps a stationary leader fixed on its map tile.
pub(super) fn bound_leader(actor: &mut Actor) {
    let mut buff = Buff::new("boss:selfBound", Value::Null);
    buff.persist = true;
    buff.flags = json!({"noMove":true,"selfBound":true,"unblockable":true});
    actor.put(buff);
}

// Prefers higher DEF, then the ordinary attack priority.
pub(super) fn by_defense(b: &Battle, enemy: usize, mut targets: Vec<usize>) -> Vec<usize> {
    b.sort_enemy_attack_targets(enemy, &mut targets);
    targets.sort_by(|&left, &right| {
        b.actors()[right]
            .defense()
            .total_cmp(&b.actors()[left].defense())
    });
    targets
}

// Allies on the given tile and its four neighbours.
pub(super) fn area_allies_in_cross(
    battle: &Battle,
    source: impl Into<Option<usize>>,
    (row, col): (i32, i32),
) -> impl Iterator<Item = usize> + '_ {
    let source = source.into();
    (0..battle.actors().len()).filter(move |&i| {
        let (y, x) = battle.actors()[i].tile();
        (y - row).abs() + (x - col).abs() <= 1 && battle.enemy_area_selectable(source, i)
    })
}

// A floating enemy cannot be blocked or displaced but keeps its walking route.
pub(super) fn set_float(actor: &mut Actor, enabled: bool) {
    const KEY: &str = "ab:float";
    if enabled {
        let mut buff = Buff::new(KEY, Value::Null);
        buff.flags = json!({"unblockable": true, "float": true, "noDisplace": true});
        buff.persist = true;
        actor.put(buff);
    } else {
        actor.remove(KEY);
    }
}

// Cuts damage that comes from the front.
pub(super) fn front_guard(
    battle: &Battle,
    target: usize,
    damage: &mut DamageEvent,
    direction: f64,
    cut: f64,
) {
    let Some(source) = damage.source else { return };
    let enemy = &battle.actors()[target];
    let attacker = &battle.actors()[source];
    if cut > 0.
        && !attacker.is_enemy()
        && matches!(damage.kind, DamageType::Phys | DamageType::Arts)
        && f64::from(attacker.tile().1 - enemy.tile().1) * direction > 0.
    {
        damage.multiplier *= (1. - cut).max(0.);
    }
}

pub(super) fn taunt(actor: &mut Actor, value: f64) {
    if value != 0. {
        let mut buff = Buff::new("ab:taunt", json!({"taunt": value}));
        buff.persist = true;
        actor.put(buff);
    }
}

// A unit that skips route waits keeps moving through
// those checkpoints for the rest of its life. Removing
// the source of that effect does not restore the waits.
pub(super) fn ignore_route_waits(battle: &mut Battle, unit: usize) {
    #[derive(Debug)]
    struct IgnoringWaits;
    if battle.actors()[unit]
        .content()
        .get::<IgnoringWaits>()
        .is_some()
    {
        return;
    }
    battle.actor_mut(unit).content_mut().insert(IgnoringWaits);
    battle.actor_mut(unit).skip_route_wait();
    battle.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| {
        if let Some(u) = b.hook_owner()
            && b.actors()[u].is_alive()
        {
            b.actor_mut(u).skip_route_wait();
        }
    });
}

/// Who a straight enemy projectile's arrival blast can hit (the same rule as the engine's path selector,
/// Battle::enemy_line_projectile).
fn projectile_selectable(a: &Actor) -> bool {
    a.is_default_ally()
        && a.is_alive()
        && !a.is_hidden()
        && !a.flag(Flag::Untargetable)
        && !a.flag(Flag::Invulnerable)
        && !a.flag(Flag::Sleep)
        // Camouflaged allies can be hit. Invisible
        // and other untargetable allies are excluded.
        && !a.flag(Flag::Stealth)
}

/// Hit every selectable ally within the blast
/// radius. Camouflage offers no protection, but
/// invisibility and other untargetable states still do.
pub(super) fn projectile_blast(battle: &Battle, x: f64, y: f64, radius: f64) -> Vec<usize> {
    (0..battle.actors().len())
        .filter(|&j| {
            projectile_selectable(&battle.actors()[j])
                && battle.actors()[j].overlaps_circle(x, y, radius)
        })
        .collect()
}
