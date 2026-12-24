use super::super::*;
use super::helpers::DamageOrigin;

impl Actor {
    /// Reapplying the same bleed replaces both the duration and its one-second clock.
    pub fn apply_enemy_bleed(&mut self, amount: f64, duration: f64) {
        let mut buff = Buff::new("ab:bleed", Value::Null);
        buff.left = duration;
        buff.enemy_bleed = Some(EnemyBleed {
            amount,
            elapsed: 0.,
        });
        self.put(buff);
    }
}

impl Battle {
    /// Bleed of the 乌萨斯 bond: 10 pulses, one per second, the first one second after the hit. Every bleed is
    /// separate, so overlapping bleeds keep their own damage and clock. Each pulse first checks that the
    /// source is alive.
    pub fn schedule_deferred_bleed(&mut self, source: usize, target: usize, amount: f64) {
        self.schedule(
            1.,
            Action::Bleed {
                source,
                target,
                // The bleed ends when the target dies, even if the unit revives or is redeployed.
                deployment: self.actors[target].seq,
                amount,
                left: 10,
            },
        );
    }

    // Fixed true damage: no hit events, no SP, no source modifiers and no invulnerability check.
    pub(crate) fn deferred_bleed_tick(&mut self, source: usize, target: usize, amount: f64) {
        let mut hit = DamageEvent::new(Some(source), DamageType::True, amount);
        hit.attack_type = AttackType::Buff;
        hit.no_sp = true;
        hit.tags = vec!["bond:ursus", "periodic"];
        self.apply_skipped_damage(target, &hit);
    }

    /// The bleed alone cannot take an operator below one HP.
    pub(in crate::engine) fn enemy_bleed_tick(&mut self, j: usize, amount: f64) {
        let mut hit = DamageEvent::new(None, DamageType::Arts, amount);
        hit.tags = vec!["enemyAbility", "bleed"];
        hit.can_dodge = false;
        hit.nonlethal = true;
        self.resolve_event(DamageOrigin::EnemyBleed, j, hit);
    }

    pub(in crate::engine) fn defensive_status(
        &mut self,
        source: Option<usize>,
        credit: Option<usize>,
        j: usize,
        damage: f64,
        is_hp_loss: bool,
    ) {
        let target = &self.actors[j];
        if !target.is_operator() {
            return;
        }
        let (alive, has_hp) = (target.alive, target.alive && target.hp.get() > 0.);
        let Some((effects, local)) = self.owner_effects_mut(j) else {
            return;
        };
        let event = simcore_model::effect_content::DamageEvent {
            source,
            credit,
            target: local,
            target_id: j,
            target_alive: alive,
            has_hp,
            enemy: false,
            amount: damage,
            is_gauge: false,
            is_hp_loss,
        };
        let conceal: Vec<_> = effects
            .seat_hooks_mut::<ConcealOnDamage>()
            .iter_mut()
            .filter_map(|h| h.on_damage(event))
            .collect();
        for duration in conceal {
            self.status(j, j, Status::Stealth, duration);
        }
    }

    pub(in crate::engine) fn apply_thorns(&mut self, source: Option<usize>, target: usize) {
        if !self.actors[target].is_operator() {
            return;
        }
        let now = self.time();
        let slot = self.field_slot(target);
        let local = target - self.field.players[slot].roster_start;
        let effects = self.field_effects_mut(slot);
        let Some(share) = effects.state.get_mut::<DamageShare>() else {
            return;
        };
        if share.members.get(local) != Some(&true) {
            return;
        }
        let Some(thorns) = &mut share.thorns else {
            return;
        };
        if now - thorns.last_at[local] < thorns.spacing - 1e-9 {
            return;
        }
        thorns.last_at[local] = now;
        let layers = effects.layers.live(thorns.layer_key);
        let amount = thorns.base_damage + thorns.damage_per_layer * layers;
        let fragile = thorns.fragile;
        let Some(source) =
            source.filter(|&i| self.actors[i].alive && self.actors[i].enemy.is_some())
        else {
            return;
        };
        if let Some((duration, multiplier)) = fragile {
            let mut event = StatusEvent::new(Status::Fragile, duration);
            event.value = Some(multiplier - 1.);
            self.apply_status(Some(target), source, event);
        }
        self.resolve_damage(
            DamageOrigin::Thorn(target),
            source,
            DamageType::Arts,
            amount,
        )
    }
}

// One draw per stack until the first success.
fn roll_injury_dodge(
    battle: &mut Battle,
    target: usize,
    event: &DamageEvent,
    probability: Option<f64>,
    stacks: usize,
) -> Option<bool> {
    if let Some(chance) = probability
        && (!(chance > 0.) || !(0..stacks).any(|_| battle.rng.draw() < chance.min(1.)))
    {
        return None;
    }
    let cancelled = !event.ignores_cancellation(DamageCancellation::Dodge);
    battle.on_dodge(target, event, cancelled);
    Some(cancelled)
}

/// Walk the target's buffs in creation order: each applies its taken-damage multiplier once per stack,
/// then its hit shield or barrier. An emptied plain shield buff is dropped.
pub(super) enum InjuryCleanup {
    Callback(InjurySettled),
    RemoveBuff(u64),
}

// Of the buffs held when the hit arrives, only the strongest reduction of each kind applies.
fn fixed_reductions(buffs: &[Buff], kind: DamageType) -> impl Iterator<Item = (u64, f64)> {
    let mut strongest = Vec::<(&str, (i32, u64, f64))>::new();
    for buff in buffs {
        let Some(reduction) = buff.injury.fixed_reduction else {
            continue;
        };
        let amount = reduction.amount(kind);
        if !amount.is_finite() || amount <= 0. {
            continue;
        }
        let group = reduction.group.unwrap_or(&buff.key);
        let priority = buff.injury.priority;
        let Some((_, held)) = strongest.iter_mut().find(|(key, _)| *key == group) else {
            strongest.push((group, (priority, buff.seq, amount)));
            continue;
        };
        let before_held =
            (priority, std::cmp::Reverse(buff.seq)) > (held.0, std::cmp::Reverse(held.1));
        if amount > held.2 || (amount == held.2 && before_held) {
            *held = (priority, buff.seq, amount);
        }
    }
    strongest
        .into_iter()
        .map(|(_, (_, seq, amount))| (seq, amount))
}

pub(super) fn injury(
    battle: &mut Battle,
    target: usize,
    damage: &mut f64,
    kind: DamageType,
    event: &DamageEvent,
    can_dodge: bool,
) -> (bool, bool, Vec<InjuryCleanup>) {
    // Ordinary stat modifiers have no damage-order work. Shields may be
    // replenished in place, so inspect current storage rather than a stale count.
    if !battle.actors[target].buffs.iter().any(|b| {
        b.reactions.is_some()
            || b.compiled.injury_mod
            || b.compiled.legacy_shield
            || (event.attack_type == AttackType::Buff && b.compiled.buff_damage)
    }) {
        return (false, false, Vec::new());
    }
    let strongest = if event.attack_type == AttackType::Buff {
        battle.actors[target]
            .buffs
            .iter()
            .filter_map(|buff| {
                if !buff.compiled.buff_damage {
                    return None;
                }
                let multiplier = buff.mods()["buffDamageMul"].as_f64()?;
                (multiplier > 1.).then_some((buff.seq, multiplier))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    } else {
        None
    };
    let dodge = match kind {
        DamageType::Phys => "dodgePhys",
        DamageType::Arts => "dodgeArts",
        _ => "",
    };
    let taken = match kind {
        DamageType::Phys => "physTakenMul",
        DamageType::Arts => "artsTakenMul",
        DamageType::Elemental => "elementalTakenMul",
        _ => "trueTakenMul",
    };
    let reductions: Vec<_> = fixed_reductions(&battle.actors[target].buffs, kind).collect();
    let mut order: Vec<_> = battle.actors[target]
        .buffs
        .iter()
        .filter_map(|b| {
            let observer = b.injury.observe;
            (observer.is_some()
                || b.injury.reaction.is_some()
                || b.injury.adjust.is_some()
                || b.injury.dodge.is_some()
                || b.shield > 0
                || b.injury
                    .conditional_shield
                    .is_some_and(|shield| shield.layers > 0)
                || (kind == DamageType::Phys && b.injury.physical_block_probability > 0.)
                || b.injury.block_probability > 0.
                || (!b.injury.energy_shield
                    && (b.compiled.legacy_shield || b.absorption > 0.)
                    && b.absorption() > 0.)
                || (b.compiled.injury_mod
                    && (!b.mods()["dmgTakenMul"].is_null()
                        || !b.mods()[taken].is_null()
                        || num(b.mods(), dodge, 0.) > 0.))
                || strongest.is_some_and(|(seq, _)| seq == b.seq)
                || reductions.iter().any(|&(seq, _)| seq == b.seq))
            .then(|| (std::cmp::Reverse(b.injury.priority), b.seq, observer))
        })
        .collect();
    order.sort_unstable_by_key(|(priority, seq, _)| (*priority, *seq));
    let mut stopped = false;
    let mut cancelled = false;
    let mut skip_dodge_after = None;
    let mut after = Vec::new();
    for (position, &(_, seq, observer)) in order.iter().enumerate() {
        let buffs = &battle.actors[target].buffs;
        let Some(index) = buffs.iter().position(|b| b.seq == seq) else {
            continue;
        };
        if !(*damage > 0.) {
            if let Some(notify) = observer {
                let buff = buffs[index].clone();
                notify(battle, target, &buff, event, *damage, cancelled);
            }
            continue;
        }
        let can_block = buffs[index]
            .injury
            .conditional_shield
            .is_some_and(|shield| shield.layers > 0 && (shield.matches)(battle, target, event));
        let buff = &buffs[index];
        let part = |key: &str| {
            buff.mods()[key]
                .as_f64()
                .filter(|v| v.is_finite())
                .unwrap_or(1.0)
        };
        let multiplier = if kind == DamageType::Elemental {
            part(taken)
        } else {
            part("dmgTakenMul") * part(taken)
        };
        for _ in 0..buff.stacks {
            *damage *= multiplier;
        }
        if *damage > 0.0
            && let Some(adjust) = buff.injury.adjust
        {
            adjust(&battle.actors[target], event, damage);
        }
        if !damage.is_finite() || *damage < 0.0 {
            *damage = 0.0;
        }
        if let Some(&(_, amount)) = reductions.iter().find(|&&(winner, _)| winner == seq) {
            *damage = (*damage - amount).max(0.);
        }
        let buffs = &mut battle.actors[target].fields.buffs;
        let buff = &mut buffs[index];
        let absorbs = buff
            .injury
            .shield_types
            .is_none_or(|types| types.contains(&kind));
        let mut consumed = false;
        let before_shield = *damage;
        if *damage > 0.0 && absorbs && buff.shield > 0 {
            buff.shield -= 1;
            *damage = 0.0;
            consumed = true;
        } else if *damage > 0.0
            && absorbs
            && !buff.injury.energy_shield
            && !buff.injury.scripted_barrier
            && buff.absorption() > 0.0
        {
            let capacity = buff.absorption();
            let absorbed = capacity.min(*damage);
            let remaining = capacity - absorbed;
            buff.set_absorption(if remaining <= 1e-9 { 0.0 } else { remaining });
            *damage -= absorbed;
            consumed = true;
        }
        // A full shield is spent even against a hit that ignores blocking; that hit then keeps its damage.
        if consumed && *damage <= 0. && event.ignores_cancellation(DamageCancellation::Block) {
            *damage = before_shield;
        }
        if let Some((winner, multiplier)) = strongest
            && seq == winner
        {
            *damage *= multiplier;
        }
        // A scripted barrier absorbs here, in buff order, rather than as an ordinary block.
        if *damage > 0. && absorbs && buff.injury.scripted_barrier && buff.absorption() > 0. {
            let capacity = buff.absorption();
            let absorbed = capacity.min(*damage);
            *damage -= absorbed;
            let left = capacity - absorbed;
            if left <= 1e-6 {
                buff.set_absorption(0.);
                after.push(InjuryCleanup::RemoveBuff(seq));
            } else {
                buff.set_absorption(left);
            }
        }
        // A layered shield is checked after the absorbing shields.
        let scripted_block = can_block && *damage > 0.;
        let mut depleted = false;
        if scripted_block && let Some(shield) = buff.injury.conditional_shield.as_mut() {
            shield.layers -= 1;
            depleted = shield.layers == 0;
            if !event.ignores_cancellation(DamageCancellation::Block) {
                *damage = 0.;
                stopped = true;
                cancelled = true;
            }
        }
        let block = if kind == DamageType::Phys && buff.injury.physical_block_probability > 0. {
            buff.injury.physical_block_probability
        } else {
            buff.injury.block_probability
        };
        let chance = num(buff.mods(), dodge, 0.);
        let stacks = buff.stacks;
        let reaction = buff.injury.reaction;
        let on_block = buff.injury.on_block;
        let scripted_dodge = buff.injury.dodge;
        let observation = observer.map(|notify| (notify, buff.clone()));
        if consumed || depleted {
            cancelled |= *damage <= 0.;
            if depleted
                || (!buff.injury.keep_empty_shield
                    && buff.shield == 0
                    && buff.absorption() == 0.0
                    && buff.state_mods().is_null()
                    && buff.flags.is_null()
                    && observer.is_none()
                    && buff.injury.conditional_shield.is_none()
                    && buff.injury.adjust.is_none()
                    && buff.injury.fixed_reduction.is_none()
                    && scripted_dodge.is_none()
                    && reaction.is_none())
            {
                let removed = buff.clone();
                battle.actors[target].remove_by_seq(seq);
                if let Some(callback) = removed.on_injury_remove {
                    callback(battle, target, &removed);
                }
            }
        }
        // The block chance is rolled before the same buff's dodge.
        if *damage > 0.
            && block > 0.
            && battle.rng.draw() < block.min(1.)
            && !event.ignores_cancellation(DamageCancellation::Block)
        {
            *damage = 0.;
            stopped = true;
            cancelled = true;
            if let Some(notify) = on_block {
                notify(battle, target);
            }
        }
        if *damage > 0.
            && let Some(reaction) = reaction
            && (reaction.ready)(battle, target, event)
        {
            // Roll only the dodge buffs that come later in this order.
            let mut dodged = false;
            if can_dodge && skip_dodge_after.is_none() {
                skip_dodge_after = Some(position);
                for &(_, later, _) in &order[position + 1..] {
                    let Some(buff) = battle.actors[target]
                        .buffs
                        .iter()
                        .find(|buff| buff.seq == later)
                    else {
                        continue;
                    };
                    let chance = num(buff.mods(), dodge, 0.);
                    let stacks = buff.stacks;
                    if roll_injury_dodge(battle, target, event, Some(chance), stacks) == Some(true)
                    {
                        *damage = 0.;
                        stopped = true;
                        cancelled = true;
                        dodged = true;
                        break;
                    }
                }
            }
            // A dodged hit still triggers this reaction,
            // although scaling its zero damage leaves zero.
            if *damage > 0. || dodged {
                after.extend(
                    (reaction.apply)(battle, target, event, damage).map(InjuryCleanup::Callback),
                );
                *damage = if damage.is_finite() {
                    damage.max(0.)
                } else {
                    0.
                };
            }
        }
        if can_dodge
            && *damage > 0.
            && let Some(dodge) = scripted_dodge
            && (dodge.matches)(battle, target, event)
            && let Some(dodged) = roll_injury_dodge(battle, target, event, dodge.probability, 1)
        {
            if dodge.consume_on_success {
                battle.actors[target].remove_by_seq(seq);
            }
            if dodged {
                *damage = 0.;
                stopped = true;
                cancelled = true;
            }
        }
        if can_dodge
            && *damage > 0.
            && skip_dodge_after.is_none_or(|earlier| position <= earlier)
            && roll_injury_dodge(battle, target, event, Some(chance), stacks) == Some(true)
        {
            stopped = true;
            cancelled = true;
            *damage = 0.;
        }
        if let Some((notify, buff)) = observation {
            notify(battle, target, &buff, event, *damage, cancelled);
        }
    }
    (stopped, cancelled, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_reduction_selects_separately_by_type_and_group() {
        let actor = Actor::default();
        let make = |key, priority, group, phys, arts| {
            let mut buff = Buff::new(key, Value::Null);
            actor.assign_buff_seq(&mut buff);
            buff.injury.priority = priority;
            buff.injury.fixed_reduction = Some(FixedDamageReduction {
                group,
                phys,
                arts,
                ..Default::default()
            });
            buff
        };
        let earlier = make("early", 1, Some("shared"), 30., 10.);
        let arts = make("arts", 0, Some("shared"), 30., 60.);
        let later = make("late", 1, Some("shared"), 30., 20.);
        let other = make("independent", 0, None, 10., 15.);
        let (early_seq, arts_seq, other_seq) = (earlier.seq, arts.seq, other.seq);
        let buffs = [later, arts, other, earlier];
        let get =
            |kind| fixed_reductions(&buffs, kind).collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            get(DamageType::Phys),
            [(early_seq, 30.), (other_seq, 10.)].into()
        );
        assert_eq!(
            get(DamageType::Arts),
            [(arts_seq, 60.), (other_seq, 15.)].into()
        );
        assert!(get(DamageType::True).is_empty());
    }
}
