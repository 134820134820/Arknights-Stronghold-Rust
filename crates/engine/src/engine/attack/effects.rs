use super::super::*;
use super::helpers::DamageOrigin;
use super::super::attributes::Compiled;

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
        let mut hit = DamageEvent::classified(
            Some(source), DamageType::True, amount,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        hit.no_sp = true;
        hit.tags = vec!["bond:ursus", "periodic"];
        self.apply_skipped_damage(target, &hit);
    }

    /// The bleed alone cannot take an operator below one HP.
    pub(in crate::engine) fn enemy_bleed_tick(&mut self, j: usize, amount: f64) {
        let mut hit = stalker_bleed(amount);
        hit.tags = vec!["enemyAbility", "bleed"];
        hit.nonlethal = true;
        self.resolve_event(DamageOrigin::EnemyBleed, j, hit);
    }

    pub(in crate::engine) fn reacts_to_landing(&self, j: usize) -> bool {
        self.actors[j].is_operator() && self.owner_effects(j).is_some_and(|(effects, local)| {
            !effects.seat_hooks::<ConcealOnDamage>().is_empty()
                || effects.state.get::<DamageShare>().is_some_and(|share| {
                    share.members.get(local) == Some(&true) && share.thorns.is_some()
                })
        })
    }

    pub(in crate::engine) fn conceal_on_damage(&mut self, j: usize) {
        if !self.actors[j].is_operator() || !self.actors[j].alive {
            return;
        }
        let Some((effects, local)) = self.owner_effects_mut(j) else {
            return;
        };
        let conceal: Vec<_> = effects
            .seat_hooks_mut::<ConcealOnDamage>()
            .iter_mut()
            .filter_map(|h| h.on_damage(local))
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
            DamagePath::NotApplicable,
            AttackType::Normal,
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
) -> bool {
    if let Some(chance) = probability
        && (!(chance > 0.) || !(0..stacks).any(|_| battle.rng.draw() < chance.min(1.)))
    {
        return false;
    }
    if event.ignores_cancellation(DamageCancellation::Dodge) {
        return false;
    }
    battle.on_dodge(target, event);
    true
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
    let taken = match kind {
        DamageType::Phys => Attr::PhysTakenMul,
        DamageType::Arts => Attr::ArtsTakenMul,
        DamageType::Elemental => Attr::ElementalTakenMul,
        _ => Attr::TrueTakenMul,
    };
    let strongest = if event.attack_type == AttackType::Buff {
        battle.actors[target]
            .buffs
            .iter()
            .filter_map(|buff| {
                let multiplier = buff.compiled.buff_damage();
                (multiplier > 1.).then_some((buff.seq, multiplier))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    } else {
        None
    };
    let dodge = match kind {
        DamageType::Phys => Some(Attr::DodgePhys),
        DamageType::Arts => Some(Attr::DodgeArts),
        _ => None,
    };
    let chance_of = |buff: &Buff| dodge.and_then(|id| Compiled::stat(buff, id)).unwrap_or(0.);
    let reductions: Vec<_> = fixed_reductions(&battle.actors[target].buffs, kind).collect();
    let mut order = Vec::new();
    for b in &battle.actors[target].buffs {
        if b.reactions.is_none() && !b.compiled.injury_mod && !b.compiled.legacy_shield
            && !strongest.is_some_and(|(seq, _)| seq == b.seq)
        {
            continue;
        }
        let observer = b.injury.observe;
        if observer.is_some()
            || b.injury.reaction.is_some()
            || b.injury.adjust.is_some()
            || b.injury.dodge.is_some()
            || b.shield > 0
            || b.injury
                .conditional_shield
                .is_some_and(|shield| shield.layers > 0)
            || (kind == DamageType::Phys && b.injury.physical_block_probability > 0.)
            || b.injury.block_probability > 0.
            || ((b.compiled.legacy_shield || b.absorption > 0.) && b.absorption() > 0.)
            || (b.compiled.injury_mod
                && (Compiled::stat(b, Attr::DmgTakenMul).is_some()
                    || Compiled::stat(b, taken).is_some() || chance_of(b) > 0.))
            || strongest.is_some_and(|(seq, _)| seq == b.seq)
            || reductions.iter().any(|&(seq, _)| seq == b.seq)
        {
            order.push((std::cmp::Reverse(b.injury.priority), b.seq, observer));
        }
    }
    order.sort_unstable_by_key(|&(priority, seq, ..)| (priority, seq));
    let mut stopped = event.cancel;
    let mut cancelled = event.cancel;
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
        let part = |id| Compiled::stat(buff, id).unwrap_or(1.);
        let multiplier = if kind == DamageType::Elemental {
            part(taken)
        } else {
            part(Attr::DmgTakenMul) * part(taken)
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
        // A scripted barrier absorbs here, in buff order.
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
        let chance = chance_of(buff);
        let stacks = buff.stacks;
        let reaction = buff.injury.reaction;
        let buff_source = buff.source;
        let on_block = buff.injury.on_block;
        let scripted_dodge = buff.injury.dodge;
        let observation = observer.map(|notify| (notify, buff.clone()));
        if consumed || depleted {
            cancelled |= *damage <= 0.;
            if consumed && buff.absorption() == 0. && buff.mods()["shield"].is_number()
                && buff.value.is_some() && let Some(source) = buff_source
            {
                // The shield and its attribute modifiers belong to one ranked grant.
                let key = buff.key.clone();
                battle.withdraw_strongest(target, &key, source);
            } else if depleted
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
                let callback = buff.on_injury_remove.map(|run| (run, buff.clone()));
                battle.actors[target].remove_by_seq(seq);
                if let Some((run, removed)) = callback {
                    run(battle, target, &removed);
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
                    let buffs = &battle.actors[target].buffs;
                    let Some(index) = buffs.iter().position(|b| b.seq == later) else {
                        continue;
                    };
                    let buff = &buffs[index];
                    let chance = chance_of(buff);
                    let stacks = buff.stacks;
                    if roll_injury_dodge(battle, target, event, Some(chance), stacks) {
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
                    (reaction.apply)(battle, target, buff_source, event, damage).map(InjuryCleanup::Callback),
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
            && roll_injury_dodge(battle, target, event, dodge.probability, 1)
        {
            if dodge.consume_on_success {
                battle.actors[target].remove_by_seq(seq);
            }
            *damage = 0.;
            stopped = true;
            cancelled = true;
        }
        if can_dodge
            && *damage > 0.
            && skip_dodge_after.is_none_or(|earlier| position <= earlier)
            && roll_injury_dodge(battle, target, event, Some(chance), stacks)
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

fn stalker_bleed(amount: f64) -> DamageEvent {
    DamageEvent::classified(
        None,
        DamageType::Arts,
        amount,
        DamagePath::NotApplicable,
        AttackType::Buff,
    )
}

#[test]
fn stalker_bleed_classification() {
    let hit = stalker_bleed(10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::NotApplicable, AttackType::Buff),
    );
}
