use super::*;

// Leaving the attack state interrupts the ability even if control ends before the attack event.
// Silence is checked when choosing the skill, not during an active cast.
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

#[derive(Debug, Default)]
pub(super) struct AttackClip {
    elapsed: f64,
}

impl AttackClip {
    // Whether this tick crosses the attack event and whether the ability has finished (including interruption).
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
        for (attack, end) in [(2., 3.466667), (2.433333, 2.933333)] {
            let mut cast = AttackClip::default();
            assert_eq!(cast.advance(attack - DT, true, attack, end), (false, false));
            assert_eq!(cast.advance(DT, false, attack, end), (false, true));

            let mut cast = AttackClip::default();
            assert_eq!(cast.advance(attack, true, attack, end), (true, false));
            assert_eq!(cast.advance(DT, true, attack, end), (false, false));
            assert_eq!(cast.advance(DT, false, attack, end), (false, true));

            let mut cast = AttackClip::default();
            assert_eq!(cast.advance(end, true, attack, end), (true, true));
        }
    }
}

// Alternate seats only within the highest blocker/taunt/regular tier.
pub(super) fn fair_order(battle: &Battle, source: usize, turn: &mut usize) -> Vec<usize> {
    let mut targets: Vec<_> = (0..battle.actors().len())
        .filter(|&target| battle.enemy_can_target(source, target, true))
        .collect();
    battle.sort_enemy_attack_targets(source, &mut targets);
    let seats = battle.player_effect_rosters().count();
    if seats < 2 || targets.len() < 2 {
        return targets;
    }
    let blocker = battle.actors()[source].blocker();
    let priority = |target: usize| {
        let (taunt, (is_regular, _)) = battle.actors()[target].enemy_target_priority();
        (blocker == Some(target), taunt, is_regular)
    };
    let top = priority(targets[0]);
    let end = targets
        .iter()
        .take_while(|&&target| priority(target) == top)
        .count();
    let mut seat = *turn;
    *turn = (seat + 1) % seats;
    let mut per_seat = vec![std::collections::VecDeque::new(); seats];
    for &target in &targets[..end] {
        per_seat[battle.field_slot(target)].push_back(target);
    }
    for output in &mut targets[..end] {
        for _ in 0..seats {
            let pick = per_seat[seat].pop_front();
            seat = (seat + 1) % seats;
            if let Some(target) = pick {
                *output = target;
                break;
            }
        }
    }
    targets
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
        actor.body_near(x, y, radius)
            && source.map_or_else(
                || actor.is_ally_aura_target(),
                |i| battle.enemy_area_selectable(i, target),
            )
    })
}

pub(super) fn final_scaler(v: f64) -> f64 {
    if v >= 0. { v } else { 1. + v }
}

pub(super) fn line_target(battle: &Battle, source: usize, dx: f64, dy: f64) -> Option<usize> {
    line_target_within(battle, source, dx, dy, 6.)
}

/// The first ally on the source's row (dx) or column (dy) within `range`, nearest first.
pub(super) fn line_target_within(
    battle: &Battle,
    source: usize,
    dx: f64,
    dy: f64,
    range: f64,
) -> Option<usize> {
    let (x, y) = battle.actors()[source].position();
    let mut best = None;
    let mut nearest = f64::INFINITY;
    for i in area_allies(battle, source, x, y, range) {
        // DIRECT_REACH
        let ally = &battle.actors()[i];
        let (ox, oy) = (ally.x - x, ally.y - y);
        let (row, col) = (oy.abs() < 0.5, ox.abs() < 0.5);
        let aligned = if dx != 0. {
            row && ox * dx > 0.
        } else if dy != 0. {
            col && oy * dy > 0.
        } else {
            row || col
        };
        if aligned {
            let distance = simcore_model::math::hypot(ox, oy);
            if distance < nearest - 1e-9 {
                best = Some(i);
                nearest = distance;
            }
        }
    }
    best
}

pub(super) fn expose(actor: &mut Actor, duration: f64, scale: f64) {
    if !actor.is_alive() || duration <= 0. {
        return;
    }
    let mut buff = Buff::new("ab:exposed", json!({"dmgTakenMul": scale}));
    buff.left = duration;
    if let Some(old) = actor.buffs().iter().find(|old| old.key == buff.key) {
        // An extend during nested damage keeps the instance in the outer injury snapshot.
        buff.seq = old.seq;
        buff.left = old.left.max(duration);
    }
    actor.put(buff);
}

pub(super) fn hurt(
    battle: &mut Battle,
    source: Option<usize>,
    target: usize,
    amount: f64,
    kind: DamageType,
) {
    enemy_hit(battle, source, target, amount, kind, &[]);
}

/// Contact with the bolt or bomb deals ranged ability
/// damage. Melee-only defenses do not intercept it.
pub(super) fn projectile_hit(
    battle: &mut Battle,
    source: usize,
    target: usize,
    amount: f64,
    kind: DamageType,
) {
    if amount <= 0. || !battle.actors()[target].is_alive() {
        return;
    }
    let mut hit = DamageEvent::new(Some(source), kind, amount);
    hit.is_skill = true;
    hit.can_dodge = false;
    hit.path = Some(simcore_engine::engine::AttackPath::Ranged);
    hit.tags.push("enemyAbility");
    battle.deal_damage(target, hit);
}

pub(super) fn enemy_hit(
    battle: &mut Battle,
    source: Option<usize>,
    target: usize,
    amount: f64,
    kind: DamageType,
    tags: &[&'static str],
) {
    if amount <= 0. || !battle.actors()[target].is_alive() {
        return;
    }
    let mut hit = DamageEvent::new(source, kind, amount);
    hit.is_skill = true;
    hit.can_dodge = false;
    hit.tags.push("enemyAbility");
    hit.tags.extend_from_slice(tags);
    battle.deal_damage(target, hit);
}

pub(super) fn child_row(x: f64, count: usize) -> impl Iterator<Item = f64> {
    (0..count).map(move |index| x + (index as f64 - (count - 1) as f64 / 2.) * 0.2)
}

pub(super) fn unblockable(actor: &mut Actor) {
    let mut buff = Buff::new("ab:unblockable", Value::Null);
    buff.persist = true;
    buff.flags = json!({"unblockable": true});
    actor.put(buff);
}

pub(super) fn low_hp_buff(actor: &mut Actor, ratio: f64, attack: f64) {
    const KEY: &str = "ab:lowhp";
    if actor.effective_hp_ratio() < ratio && !actor.buffs().iter().any(|buff| buff.key == KEY) {
        let mut buff = Buff::new(KEY, json!({"atkPct": attack}));
        buff.persist = true;
        actor.put(buff);
    }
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
    if !(amount > 0.) || !battle.actors()[target].is_alive() {
        return;
    }
    let mut damage = DamageEvent::new(Some(source), DamageType::Element, amount);
    damage.element = Some(element);
    damage.ignore_select = ignore_select;
    damage.tags.push("enemyAbility");
    battle.deal_damage(target, damage);
}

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

pub(super) fn bound_leader(actor: &mut Actor) {
    let mut buff = Buff::new("boss:selfBound", Value::Null);
    buff.persist = true;
    buff.flags = json!({"noMove":true,"selfBound":true,"unblockable":true});
    actor.put(buff);
}

pub(super) fn by_defense(b: &Battle, enemy: usize, mut targets: Vec<usize>) -> Vec<usize> {
    b.sort_enemy_attack_targets(enemy, &mut targets);
    targets.sort_by(|&left, &right| {
        b.actors()[right]
            .defense()
            .total_cmp(&b.actors()[left].defense())
    });
    targets
}

pub(super) fn area_allies_in_cross(
    battle: &Battle,
    source: usize,
    (row, col): (i32, i32),
) -> impl Iterator<Item = usize> + '_ {
    (0..battle.actors().len()).filter(move |&i| {
        let (y, x) = battle.actors()[i].tile();
        (y - row).abs() + (x - col).abs() <= 1 && battle.enemy_area_selectable(source, i)
    })
}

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
        && (attacker.position().0 - enemy.position().0) * direction > 1e-6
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

pub(super) fn double_hit(
    battle: &mut Battle,
    source: usize,
    target: usize,
    kind: DamageType,
    penetration: f64,
) {
    if !battle.actors()[target].is_alive() {
        return;
    }
    let mut event = DamageEvent::new(Some(source), kind, battle.actors()[source].attack());
    event.tags = vec!["enemyAbility", "secondHit"];
    event.def_ignore_pct = penetration;
    battle.deal_damage(target, event);
}

// An aura ends on all its recipients as soon as its source leaves the field,
// including by death, leak or absorption. Other sources retain their grants.
pub(super) fn drop_aura_on_departure(battle: &mut Battle, source: usize, key: fn(usize) -> String) {
    #[derive(Debug)]
    struct AuraKey(fn(usize) -> String);
    battle.actor_mut(source).content_mut().insert(AuraKey(key));
    battle
        .hooks_mut()
        .on_death_context
        .on_owned(source, 40, false, |b, i, _, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(key) = b.actors()[i].content().get::<AuraKey>().map(|k| (k.0)(i)) else {
                return;
            };
            for actor in b.actors_mut() {
                actor.remove(&key);
            }
        });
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
    !a.is_enemy()
        && a.is_alive()
        && !a.is_hidden()
        && !a.is_device()
        && !a.flag(Flag::Untargetable)
        && !a.flag(Flag::Invulnerable)
        && !a.flag(Flag::Sleep)
        && !a.flag(Flag::Stealth)
}

pub(super) fn projectile_blast(battle: &Battle, x: f64, y: f64, radius: f64) -> Vec<usize> {
    (0..battle.actors().len())
        .filter(|&j| {
            projectile_selectable(&battle.actors()[j]) && battle.actors()[j].body_near(x, y, radius)
        })
        .collect()
}
