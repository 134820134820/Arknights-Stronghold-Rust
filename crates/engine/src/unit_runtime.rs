use super::*;

#[derive(Debug, Default)]
struct DeploymentDiscount(f64);

/// Every return of the card to the deck raises its cost by half of the original, up to double, rounded down. A summon
/// always costs the original, so only operators count returns.
pub(super) fn raised_card_cost(raw: f64, recycles: u32) -> f64 {
    (raw * (1. + 0.5 * f64::from(recycles)).min(2.) + 1e-9).floor()
}

#[derive(Debug)]
struct CardDeploymentCost {
    raw: f64,
    override_cost: Option<f64>,
    pending_spawn: bool,
    retry_on_finish: Option<u32>,
}

impl CardDeploymentCost {
    fn new(raw: f64) -> Self {
        Self {
            raw,
            override_cost: None,
            pending_spawn: false,
            retry_on_finish: None,
        }
    }

    fn set_override(&mut self, cost: f64) {
        self.override_cost = Some(cost);
        self.pending_spawn = true;
    }

    fn cleanup(&mut self, card_found: bool) -> bool {
        if card_found {
            self.override_cost = None;
        }
        card_found
    }

    fn on_spawn(&mut self, deployment: u32, card_found: bool) {
        if std::mem::take(&mut self.pending_spawn) {
            let cleared = self.cleanup(card_found);
            self.retry_on_finish = (!cleared).then_some(deployment);
        }
    }

    fn on_finish(&mut self, deployment: u32, card_found: bool) {
        if self.retry_on_finish == Some(deployment) {
            self.retry_on_finish = None;
            self.cleanup(card_found);
        }
    }
}

#[cfg(test)]
mod card_deployment_cost_tests {
    use super::{CardDeploymentCost, raised_card_cost};

    /// Half the base cost more each time, rounded down: 24 then 36, 19 then 28, 13 then 19,
    /// and 9 then 13 then 18.
    #[test]
    fn each_return_to_the_deck_raises_the_cost_by_half_up_to_double() {
        for (raw, recycles, paid) in [
            (24., 1, 36.),
            (19., 1, 28.),
            (13., 1, 19.),
            (9., 0, 9.),
            (9., 1, 13.),
            (9., 2, 18.),
            (9., 5, 18.),
        ] {
            assert_eq!(raised_card_cost(raw, recycles), paid, "{raw} after {recycles}");
        }
    }

    #[test]
    fn retry_only_on_the_failed_card_holders_finish() {
        for (found_on_spawn, found_on_finish, expected) in [
            (true, true, None),
            (false, true, None),
            (false, false, Some(22.)),
        ] {
            let mut a = CardDeploymentCost::new(10.);
            let mut b = CardDeploymentCost::new(22.);
            a.set_override(22.);
            b.set_override(10.);
            a.on_spawn(1, found_on_spawn);
            assert_eq!(a.retry_on_finish, (!found_on_spawn).then_some(1));
            a.on_finish(2, true);
            assert_eq!(a.override_cost, (!found_on_spawn).then_some(22.));
            a.on_finish(1, found_on_finish);
            a.on_spawn(3, true);
            assert_eq!(a.override_cost, expected);
            assert_eq!(b.override_cost, Some(10.));
        }
    }
}

#[derive(Debug, Default)]
struct UnitRuntime {
    stored_energy: usize,
    periodic_progress: f64,
    funnel_target: Option<(usize, f64)>,
    funnel_maximum: Option<f64>,
    released_ramps: Vec<(usize, f64)>,
    released_funnel: Option<FunnelRelease>,
}

#[derive(Debug)]
struct FunnelRelease {
    cooldown: f64,
    target: Option<usize>,
    scale: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FunnelImpact {
    Primary,
    Secondary,
    Released,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UnitImpact {
    pub(super) source_attack: Option<u32>,
    pub(super) attack_scale: f64,
    pub(super) main_target: Option<usize>,
    pub(super) path: AttackPath,
    pub(super) funnel: Option<FunnelImpact>,
    pub(super) funnel_body_hits: Option<std::num::NonZeroUsize>,
    pub chain: Option<Chain>,
    pub splash: f64,
    pub(super) live_splash: bool,
    pub(super) splash_hits_fly: bool,
    pub energy: usize,
    pub main_damage_dealt: f64,
    pub bonus_arts_scale: f64,
    push: Option<f64>,
    target_atk_debuff: Option<(f64, f64)>,
    /// The attack was made with the skill's profile; a projectile keeps it after the skill ends.
    skill: bool,
}

impl UnitImpact {
    pub fn source_attack(self) -> Option<u32> {
        self.source_attack
    }

    /// Effective profile scale fixed at launch, before live attack modifiers.
    pub fn attack_scale(self) -> f64 {
        self.attack_scale
    }

    /// The main actor at landing, when its original deployment still exists.
    pub fn main_target(self) -> Option<usize> {
        self.main_target
    }

    pub fn is_ranged(self) -> bool {
        self.path == AttackPath::Ranged
    }

    pub fn is_skill(self) -> bool {
        self.skill
    }
}

#[derive(Debug)]
pub(super) struct SpiritPulse {
    source: usize,
    anchor: (f64, f64),
    skill: SpiritSkill,
    remaining: usize,
}

impl Actor {
    pub fn base_sp_cost(&self) -> Option<f64> {
        Some(self.op.as_ref()?.skill.as_ref()?.cost)
    }
    /// SP cost after active modifiers and rounding.
    pub fn current_sp_cost(&self) -> Option<f64> {
        self.skill_definition().map(|skill| self.sp_cost(skill))
    }

    pub fn base_attack_speed(&self) -> f64 {
        self.base.aspd
    }

    /// The new cost is stored as an integer at once. A later effect reads that cost,
    /// including any active flat adjustment, before it rounds again.
    pub fn set_sp_cost(&mut self, cost: f64) {
        let Some(c) = self.op.clone() else { return };
        let Some(k) = &c.skill else { return };
        let total = self.total_skill_points(k);
        self.skill_cost_override = Some(cost - self.skill_cost_flat);
        self.price_skill();
        if k.kind == SkillKind::Passive {
            return;
        }
        // A cost change alters the maximum SP, not the SP held. Stored charges are split again at the new
        // price. Any excess stays on the last bar until the next SP reduction.
        self.charges = 0;
        self.sp = total;
        self.normalize_sp(k);
        let cost = self.sp_cost(k);
        if cost > 0. {
            self.sp += (total - k.charges as f64 * cost).max(0.);
        }
    }

    pub(super) fn sp_cost(&self, k: &SkillContent) -> f64 {
        if self.buff_seq.may_skip() { self.skill_price } else { self.price_of(k) }
    }

    fn price_of(&self, k: &SkillContent) -> f64 {
        let cost = crate::math::floor(self.skill_cost_override.unwrap_or(k.cost) + self.skill_cost_flat);
        if cost.is_finite() {
            cost.max(0.)
        } else {
            k.cost
        }
    }

    /// The cost of the unit's skill changes only with its modifiers.
    pub(super) fn price_skill(&mut self) {
        if let Some(k) = self.op.as_ref().and_then(|c| c.skill.as_ref()) {
            self.skill_price = self.price_of(k);
        }
    }

    pub(super) fn normalize_sp(&mut self, k: &SkillContent) {
        if k.kind == SkillKind::Passive {
            return;
        }
        let cost = self.sp_cost(k);
        if cost <= 0. {
            if self.sp > 0. {
                self.sp = 0.;
                self.charges = k.charges;
            }
            return;
        }
        while self.sp > cost - 1e-9 && self.charges < k.charges {
            self.charges += 1;
            self.sp = if self.charges < k.charges {
                (self.sp - cost).max(0.)
            } else {
                cost
            };
        }
        self.sp = self.sp.min(cost);
    }

    pub fn skill_sp_type(&self) -> Option<SpType> {
        self.op.as_ref()?.skill.as_ref().map(|k| k.sp_type)
    }

    pub fn skill_rounds(&self) -> usize {
        self.ammo
    }

    pub fn ammo_skill_running(&self) -> bool {
        self.active
            && self
                .op
                .as_ref()
                .and_then(|u| u.skill.as_ref())
                .is_some_and(|s| s.kind == SkillKind::Ammo)
    }

    pub fn attack_count(&self) -> u32 {
        self.attacks
    }

    pub fn add_ammo(&mut self, count: usize) {
        if self.active
            && self
                .op
                .as_ref()
                .and_then(|u| u.skill.as_ref())
                .is_some_and(|k| k.kind == SkillKind::Ammo)
        {
            if count > 0 && self.last_round {
                // nothing to refill once the magazine is about to close
                if self.time_left <= self.dt() + 1e-9 {
                    return;
                }
                self.last_round = false;
                self.set_skill_time_left(None);
            }
            self.ammo = self.ammo.saturating_add(count);
        }
    }

    pub fn funnel_target(&self) -> Option<(usize, f64)> {
        self.content
            .get::<UnitRuntime>()
            .and_then(|state| state.funnel_target)
    }

    pub fn set_funnel_target(&mut self, target: Option<(usize, f64)>) {
        self.fields
            .content
            .get_or_default::<UnitRuntime>()
            .funnel_target = target;
    }

    /// The drone damage ramp uses the holder's current limit at impact.
    pub fn funnel_profile(&self) -> Option<Funnel> {
        let mut profile = self.op.as_ref()?.profile.funnel.clone()?;
        if let Some(maximum) = self
            .content
            .get::<UnitRuntime>()
            .and_then(|s| s.funnel_maximum)
        {
            profile.maximum = maximum;
        }
        Some(profile)
    }

    pub fn set_funnel_maximum(&mut self, maximum: Option<f64>) {
        self.fields
            .content
            .get_or_default::<UnitRuntime>()
            .funnel_maximum = maximum;
    }

    /// Initial redeployments can restore stored SP instead of accepting starting grants.
    pub fn has_carried_skill_points(&self) -> bool {
        self.carry.sp.is_some()
    }

    pub(super) fn clear_deployment_discount(&mut self) {
        if let Some(discount) = self.fields.content.get_mut::<DeploymentDiscount>() {
            discount.0 = 0.;
        }
    }

    /// Clear collected SP and all ready charges when a binding becomes inactive.
    pub fn clear_skill_points(&mut self) {
        self.sp = 0.;
        self.charges = 0;
    }

    pub fn set_no_attack(&mut self, value: bool) {
        if let Some(unit) = self.op.as_mut() {
            Rc::make_mut(unit).profile.no_attack = value;
        }
    }

    pub fn set_splash_radius(&mut self, radius: f64) {
        if let Some(op) = &mut self.op {
            Rc::make_mut(op).profile.splash_radius = radius;
        }
    }

    pub fn set_aftershock_profile(&mut self, radius: f64, count: usize) {
        if let Some(op) = &mut self.op {
            let p = &mut Rc::make_mut(op).profile;
            p.splash_radius = radius;
            if let Some(shocks) = &mut p.aftershocks {
                shocks.count = count;
            }
        }
    }

    /// Time of the last damaging hit, recorded before the damage-taken handlers run.
    pub fn last_hit_time(&self) -> f64 {
        self.last_hit_at
    }

    pub fn base_deployment_cost(&self) -> f64 {
        self.op.as_ref().map_or(0., |unit| unit.stats.cost)
    }
    pub fn set_base_deployment_cost(&mut self, cost: f64) {
        if let Some(unit) = self.op.as_mut() {
            if self.fields.content.get::<CardDeploymentCost>().is_none() {
                self.fields
                    .content
                    .insert(CardDeploymentCost::new(unit.stats.cost));
            }
            Rc::make_mut(unit).stats.cost = cost.max(0.);
        }
    }
    /// Original card data, before raw overrides or runtime discounts.
    pub fn raw_deployment_cost(&self) -> f64 {
        self.content
            .get::<CardDeploymentCost>()
            .map_or_else(|| self.base_deployment_cost(), |card| card.raw)
    }

    pub fn set_card_cost_override(&mut self, cost: f64) {
        if self.fields.content.get::<CardDeploymentCost>().is_none() {
            self.fields
                .content
                .insert(CardDeploymentCost::new(self.base_deployment_cost()));
        }
        self.fields
            .content
            .get_mut::<CardDeploymentCost>()
            .unwrap()
            .set_override(cost);
    }

    /// Raw card cost after an override, before the card's ordinary cost modifiers.
    pub fn card_base_deployment_cost(&self) -> f64 {
        self.content.get::<CardDeploymentCost>().map_or_else(
            || self.base_deployment_cost(),
            |card| card.override_cost.unwrap_or(card.raw),
        )
    }
    pub fn is_waiting_operator(&self) -> bool {
        self.is_down_card() && !self.benched
    }

    /// An operator card between two deployments, on the board or in the hand.
    fn is_down_card(&self) -> bool {
        self.op.is_some() && self.token.is_none() && !self.alive && !self.removed
    }

    /// While respawning is disabled the redeployment timer never runs out.
    pub fn disable_card_respawn(&mut self) -> bool {
        if !self.is_down_card() || !self.respawn.is_finite() {
            return false;
        }
        self.respawn = f64::INFINITY;
        true
    }

    pub fn enable_card_respawn(&mut self, now: f64, wait_first_period: bool) {
        if self.is_down_card() && self.respawn == f64::INFINITY {
            self.respawn = now;
            if wait_first_period && !self.has_reborn_card() {
                self.respawn +=
                    self.op.as_ref().unwrap().stats.respawn_time * self.mul(Attr::RedeployMul);
            }
        }
    }

    pub fn scale_redeployment_delay(&mut self, now: f64, factor: f64) {
        if self.respawn.is_finite() {
            self.respawn = now + (self.respawn - now).max(0.) * factor;
        }
    }
    /// What the card costs now: the raised
    /// cost times the scales, rounded down, then the flat changes.
    pub fn redeployment_cost(&self) -> f64 {
        let discount = self.content.get::<DeploymentDiscount>().map_or(0., |d| d.0);
        let delta = self.base_deployment_cost() - self.raw_deployment_cost() - discount;
        // A revive card scales the cost by its cost_scale 0.
        let card = if self.has_reborn_card() { 0. } else { 1. };
        let raised = raised_card_cost(self.card_base_deployment_cost(), self.recycles);
        ((raised * self.mul(Attr::CostMul) * card + 1e-9).floor() + delta).max(0.)
    }

    /// Store one unit of attack energy when below the cap; true when stored.
    pub(super) fn unit_runtime_store(&mut self, cap: usize) -> bool {
        if cap == 0 {
            return false;
        }
        let state = self.fields.content.get_or_default::<UnitRuntime>();
        if state.stored_energy < cap {
            state.stored_energy += 1;
            true
        } else {
            false
        }
    }
}

impl Battle {
    pub(super) fn card_cost_deployment_event(&mut self, unit: usize, spawn: bool) {
        let actor = &mut self.actors[unit];
        let Some(cost) = actor.fields.content.get_mut::<CardDeploymentCost>() else {
            return;
        };
        // A roster slot represents one card instance throughout its deployments.
        let card_found = actor.op.is_some()
            && !actor.removed
            && actor
                .field_owner
                .is_some_and(|seat| self.field.players.get(seat).is_some());
        if spawn {
            cost.on_spawn(actor.seq, card_found);
        } else {
            cost.on_finish(actor.seq, card_found);
        }
    }

    // Only undeployed guards of the deploying unit's player get the discount.
    pub(super) fn discount_undeployed_guards(&mut self, source: usize, cut: f64, cap: f64) {
        let owner = self.actors[source].field_owner;
        for actor in &mut self.actors[..self.operator_end] {
            if actor.field_owner != owner || actor.alive || actor.removed || !actor.is_operator() {
                continue;
            }
            if let Some(unit) = actor
                .op
                .as_ref()
                .filter(|unit| unit.profession == "WARRIOR")
            {
                let discount = actor.fields.content.get_or_default::<DeploymentDiscount>();
                discount.0 = (discount.0 + cut).min(cap).min(unit.stats.cost);
            }
        }
    }

    pub(super) fn spawn_unit_spirit(&mut self, source: usize, skill: SpiritSkill) {
        let Some(target) = self
            .targets_filtered(source, false, true, false)
            .first()
            .copied()
        else {
            return;
        };
        let actor = &self.actors[target];
        self.schedule(
            skill.interval,
            Action::Spirit(SpiritPulse {
                source,
                anchor: (actor.x, actor.y),
                skill,
                remaining: skill.count,
            }),
        );
    }

    pub(super) fn spirit_pulse(&mut self, pulse: &mut SpiritPulse) -> Option<f64> {
        let actor = &self.actors[pulse.source];
        if !actor.alive || !actor.active {
            return None;
        }
        for j in self.foes_overlapping_circle(pulse.anchor, pulse.skill.radius) {
            if !self.actors[j].alive {
                continue;
            }
            let atk = self.actors[pulse.source].s.atk;
            self.damage_non_attack(
                pulse.source,
                j,
                DamageType::Arts,
                atk * pulse.skill.arts_scale,
            );
            if pulse.skill.neural_scale > 0.0
                && self.actors[j].alive
                && self.actors[j]
                    .buffs
                    .iter()
                    .any(|buff| buff.key == "neuralBurst")
            {
                self.damage_non_attack(
                    pulse.source,
                    j,
                    DamageType::Elemental,
                    atk * pulse.skill.neural_scale,
                );
            }
        }
        pulse.remaining -= 1;
        (pulse.remaining > 0).then_some(pulse.skill.interval)
    }

    fn unit_attacks_allies(&self, i: usize) -> bool {
        let actor = &self.actors[i];
        actor.active && actor.attacks_allies()
    }

    pub(super) fn unit_refuses_status(&self, i: usize, status: Status) -> bool {
        self.unit_attacks_allies(i) && status.is_abnormal()
    }

    // Select at least one target, up to block count.
    // Prefer the operator's own blocked enemies, then
    // other units in range by taunt. At equal taunt
    // allies precede unblocked enemies. Ally ties go
    // to the most recent deployment.
    fn friendly_attack_cap(&self, i: usize) -> usize {
        (self.actors[i].s.block.max(0.0) as usize).max(1)
    }

    fn friendly_attack_targets(&self, i: usize) -> Vec<usize> {
        let range = self.unit_range(i);
        let mut out: Vec<usize> = self
            .allies()
            .filter_map(|(j, target)| {
                (i != j
                    && target.alive
                    && !target.hidden
                    && target.op.is_some()
                    && !target.device
                    && !target.flag(Flag::Isolated)
                    && self.inside_range(i, j, &range))
                .then_some(j)
            })
            .collect();
        out.sort_by(|&a, &b| {
            let (p, q) = (&self.actors[a], &self.actors[b]);
            q.s.taunt
                .total_cmp(&p.s.taunt)
                .then(q.aggro.cmp(&p.aggro))
                .then(a.cmp(&b))
        });
        out.truncate(self.friendly_attack_cap(i));
        out
    }

    pub(super) fn unit_append_friendly_targets(&self, i: usize, targets: &mut Vec<usize>) {
        if self.unit_attacks_allies(i) && targets.iter().any(|&j| self.actors[j].enemy.is_some()) {
            let cap = self.friendly_attack_cap(i);
            let (own, rest): (Vec<usize>, Vec<usize>) = targets
                .iter()
                .partition(|&&j| self.actors[j].blocker == Some(i));
            // The free slots by hatred: higher taunt level first, then allies before her non-blockees, each
            // group in its own order (allies by aggro order, enemies in the selector's order).
            let mut fill: Vec<(f64, u8, usize, usize)> = self
                .friendly_attack_targets(i)
                .into_iter()
                .enumerate()
                .map(|(k, j)| (self.actors[j].s.taunt, 0, k, j))
                .chain(
                    rest.into_iter()
                        .enumerate()
                        .map(|(k, j)| (self.actors[j].s.taunt, 1, k, j)),
                )
                .collect();
            fill.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            *targets = own;
            targets.extend(fill.into_iter().map(|e| e.3));
            targets.truncate(cap);
        }
    }

    pub(super) fn unit_end_tick(&mut self, i: usize) {
        let actor = &self.actors[i];
        if !self.unit_attacks_allies(i)
            || !actor.alive
            || actor.hidden
            || !actor.attack_ready()
            || actor.flag(Flag::Stun)
            || actor.flag(Flag::Disarm)
        {
            return;
        }
        let targets = self.friendly_attack_targets(i);
        if !targets.is_empty() {
            // her attack at the allies is the attack ability's cast (begin_attack: with a wind-up when
            // its timing is known, else at once)
            self.begin_attack(i, &targets);
        }
    }

    pub(super) fn unit_death(&mut self, i: usize) {
        let actor = &self.actors[i];
        let Some(unit) = actor.op.clone() else {
            return;
        };
        let (x, y, atk) = (actor.x, actor.y, actor.s.atk);
        for talent in &unit.talents {
            let Talent::DeathArts {
                scale,
                radius,
                stun,
            } = *talent
            else {
                continue;
            };
            // The talent hits every enemy present in
            // the circle, including invisible, sleeping
            // and otherwise untargetable enemies.
            let caught: Vec<usize> = self
                .field_foes()
                .filter_map(|(j, a)| (!a.hidden && a.overlaps_circle(x, y, radius)).then_some(j))
                .collect();
            for j in caught {
                self.damage_non_attack(i, j, DamageType::Arts, atk * scale);
                if self.actors[j].alive && stun > 0.0 {
                    self.status(i, j, Status::Stun, stun);
                }
            }
        }
    }

    pub fn notify_merchant_pay(&mut self, unit: usize, cost: &mut f64, cancel: &mut bool) {
        self.on_merchant_pay(unit, cost, cancel);
    }

    pub(super) fn reset_unit_runtime(&mut self, i: usize) {
        if let Some(state) = self.actors[i].fields.content.get_mut::<UnitRuntime>() {
            *state = UnitRuntime::default();
        }
        let unit = self.actors[i].op.clone().unwrap();
        for t in &unit.talents {
            if let Talent::AfterDeployment { key, after, mods } = t {
                self.schedule(
                    *after,
                    Action::Talent {
                        unit: i,
                        deployment: self.actors[i].seq,
                        key: key.clone(),
                        modifiers: mods.clone(),
                    },
                );
            }
        }
    }

    /// A trait may spend its ready attack on another action, such as a reload.
    pub fn set_attack_action(&mut self, i: usize, act: fn(&mut Battle, usize) -> bool) {
        self.actors[i].attack_action = Some(act);
    }

    pub fn had_attack_target(&self, i: usize) -> Option<bool> {
        self.actors[i].had_target
    }

    pub(super) fn unit_can_attack(&mut self, i: usize) -> bool {
        if let Some(act) = self.actors[i].attack_action
            && !act(self, i)
        {
            return false;
        }
        if !self.attack_allowed(i, AttackCheck::Ready) {
            return false;
        }
        let actor = &self.actors[i];
        if actor.boomerangs_out.0 == actor.seq && actor.boomerangs_out.1 > 0 {
            return false;
        }
        let unit = actor.op.as_ref().unwrap();
        if unit.profile.binding_attack.is_none() {
            return true;
        }
        // The binding trait allows an attack only with an enemy in range or blocked. Registered ally
        // targets are added later by normal target acquisition, after this gate has passed.
        self.targets_filtered(i, true, false, false)
            .into_iter()
            .any(|j| self.actors[j].is_enemy())
    }

    pub(super) fn unit_release_energy(&mut self, i: usize) -> usize {
        self.actors[i]
            .fields
            .content
            .get_mut::<UnitRuntime>()
            .map_or(0, |state| std::mem::take(&mut state.stored_energy))
    }

    pub(super) fn unit_skill_started(&mut self, i: usize, skill: &SkillContent) {
        let now = self.time();
        let actor = &mut self.actors[i];
        if let Some(state) = actor.fields.content.get_mut::<UnitRuntime>() {
            state.periodic_progress = 0.0;
            state.released_ramps.clear();
        }
        if skill.kind == SkillKind::Ammo {
            let elapsed = now - actor.deployed_at;
            for talent in &actor.op.as_ref().unwrap().talents {
                actor.ammo += talent.extra_ammo(elapsed) as usize;
            }
        }
        if skill.attack_allies_and_ignore_abnormal {
            actor.fields.buffs.retain(|buff| !buff.abnormal);
            actor.recalc();
        }
        let release = skill.release_funnel.as_ref().map(|_| FunnelRelease {
            cooldown: actor.attack_period(),
            target: None,
            scale: None,
        });
        if let Some(state) = actor.fields.content.get_mut::<UnitRuntime>() {
            state.released_funnel = release;
        } else if release.is_some() {
            actor
                .fields
                .content
                .get_or_default::<UnitRuntime>()
                .released_funnel = release;
        }
    }

    pub(super) fn unit_skill_tick(&mut self, i: usize, skill: &SkillContent) {
        if let Some(release) = &skill.release_funnel {
            self.unit_released_funnel_tick(i, release);
        }
        let Some(periodic) = &skill.periodic_damage_to_bound else {
            return;
        };
        let dt = self.dt();
        self.actors[i]
            .fields
            .content
            .get_or_default::<UnitRuntime>()
            .periodic_progress += dt;
        for _ in 0..8 {
            let progress = &mut self.actors[i]
                .fields
                .content
                .get_or_default::<UnitRuntime>()
                .periodic_progress;
            if *progress < periodic.interval - 1e-9 {
                break;
            }
            *progress -= periodic.interval;
            // Targetable enemies in the current range, in index order: range tiles first, then arrival.
            let all = targeting::Aim {
                can_hit_fly: true,
                ..Default::default()
            };
            let keys = self.actors[i].range_keys.clone();
            for j in self.enemies_in_keys(&keys, all) {
                if !self.actors[j].flag(Flag::Bind) {
                    continue;
                }
                let mut event = DamageEvent::from_tags(
                    Some(i),
                    DamageType::Arts,
                    self.actors[i].s.atk * periodic.scale,
                    vec!["dot"],
                );
                event.is_skill = true;
                event.can_dodge = false;
                self.deal_damage(j, event);
            }
        }
    }

    fn unit_released_funnel_tick(&mut self, i: usize, release: &ReleasedFunnel) {
        let Some(mut state) = self.actors[i]
            .fields
            .content
            .get_mut::<UnitRuntime>()
            .and_then(|state| state.released_funnel.take())
        else {
            return;
        };
        let dt = self.dt();
        // The drone follows the body's attack target. When
        // that target disappears, recall the drone and send
        // it again on the body's next attack during the skill.
        {
            state.cooldown -= dt;
            if state.target.is_some_and(|j| !self.actors[j].alive) {
                state.target = None;
            } else {
                if let Some(j) = state.target.filter(|_| state.cooldown <= 1e-9) {
                    let actor = &self.actors[i];
                    state.cooldown = actor.attack_period();
                    let Some(f) = actor.funnel_profile() else {
                        self.fault
                            .get_or_insert_with(|| "missing funnel profile".into());
                        return;
                    };
                    let scale = f.next_scale(state.scale);
                    state.scale = Some(scale);
                    let amount = actor.s.atk * actor.mul(Attr::AtkScaleMul) * scale;
                    self.damage_non_attack(i, j, DamageType::Arts, amount);
                    if let Some(stun) = release.stun(self.actors[j].alive, &mut self.rng) {
                        self.status(i, j, Status::Stun, stun);
                    }
                }
            }
        }
        self.actors[i]
            .fields
            .content
            .get_or_default::<UnitRuntime>()
            .released_funnel = Some(state);
    }

    /// During a drone skill, a body attack sends an idle drone to its
    /// main target. The first drone hit follows one attack interval
    /// later.
    pub(super) fn unit_dispatch_released_funnel(&mut self, i: usize, target: Option<usize>) {
        let Some(j) = target else { return };
        if !self.actors[i].fields.active {
            return;
        }
        let interval = self.actors[i].attack_period();
        if let Some(state) = self.actors[i]
            .fields
            .content
            .get_mut::<UnitRuntime>()
            .and_then(|state| state.released_funnel.as_mut())
            .filter(|state| state.target.is_none())
        {
            state.target = Some(j);
            state.scale = None;
            state.cooldown = interval;
        }
    }

    pub(super) fn unit_impact(&self, i: usize, index: usize) -> UnitImpact {
        let actor = &self.actors[i];
        let Some(c) = &actor.op else {
            return UnitImpact::default();
        };
        let skill = c.skill.as_ref().filter(|k| actor.uses_skill_attack(k));
        UnitImpact {
            source_attack: None,
            attack_scale: 1.,
            main_target: None,
            path: AttackPath::Melee,
            funnel: (c.profile.funnel.is_some()
                && !skill.is_some_and(|k| k.attack.suppress_funnel || k.release_funnel.is_some()))
            .then_some(
                if skill.is_some_and(|k| matches!(k.attack.funnel_attack, FunnelAttack::Released)) {
                    FunnelImpact::Released
                } else if index == 0 {
                    FunnelImpact::Primary
                } else {
                    FunnelImpact::Secondary
                },
            ),
            funnel_body_hits: skill.and_then(|k| match k.attack.funnel_attack {
                FunnelAttack::BodyHits(hits) => Some(hits),
                _ => None,
            }),
            chain: skill.and_then(|k| k.attack.chain).or(c.profile.chain),
            splash: skill
                .and_then(|k| k.attack.splash_radius)
                .unwrap_or(c.profile.splash_radius),
            live_splash: false,
            splash_hits_fly: !(c.profile.ground_only || c.profile.splash_ground_only)
                && (self.attack_aim(i).can_hit_fly
                    || skill.is_some_and(|k| k.attack.splash_hits_fly)),
            energy: 0,
            main_damage_dealt: 0.,
            bonus_arts_scale: 0.,
            push: skill.and_then(|k| k.attack.push),
            target_atk_debuff: skill.and_then(|k| k.attack.target_atk_debuff),
            skill: skill.is_some_and(|k| {
                k.attack.enabled
                    || k.attack.can_hit_fly.is_some()
                    || k.target_priority.is_some()
                    || k.max_targets.is_some()
                    || k.range.is_some()
                    || k.range_extend.is_some()
                    || k.attack.all_in_range
            }),
        }
    }

    pub(super) fn unit_funnel_scale(
        &mut self,
        i: usize,
        j: usize,
        impact: UnitImpact,
    ) -> Option<f64> {
        if impact.funnel.is_none() || !self.actors[j].alive {
            return None;
        }
        let source = &mut self.actors[i];
        let funnel = source.funnel_profile()?;
        let active = source.active;
        let state = source.fields.content.get_or_default::<UnitRuntime>();
        if matches!(impact.funnel, Some(FunnelImpact::Released)) {
            if !active {
                return Some(funnel.initial);
            }
            let ramp = if let Some((_, ramp)) = state
                .released_ramps
                .iter_mut()
                .find(|(target, _)| *target == j)
            {
                *ramp = funnel.next_scale(Some(*ramp));
                *ramp
            } else {
                state.released_ramps.push((j, funnel.initial));
                funnel.initial
            };
            return Some(ramp);
        }
        let held = state
            .funnel_target
            .filter(|(target, _)| *target == j)
            .map(|(_, scale)| scale);
        let scale = funnel.next_scale(held);
        state.funnel_target = Some((j, scale));
        Some(scale)
    }

    pub(super) fn unit_after_hit(&mut self, i: usize, j: usize, impact: UnitImpact) {
        if !self.actors[j].alive || self.actors[j].enemy.is_none() {
            return;
        }
        if let Some(force) = impact.push {
            self.wild_mane_push(i, j, force);
        }
        if let Some((attack, duration)) = impact.target_atk_debuff {
            // one for each source
            let mut buff = Buff::new(&format!("frncat:s1:{}", i + 1), json!({"atkPct": attack}));
            buff.left = duration;
            buff.source = Some(i);
            self.actors[j].put(buff);
        }
        let source = &self.actors[i];
        let Some(binding) = source
            .op
            .as_ref()
            .and_then(|c| c.profile.binding_attack.as_ref())
        else {
            return;
        };
        let p = binding.probability
            * if source.active {
                binding.active_multiplier
            } else {
                1.0
            };
        let duration = binding.duration;
        if p > 0.0 && (0..=impact.energy).any(|_| self.rng.draw() < p.min(1.0)) {
            self.status(i, j, Status::Bind, duration);
        }
    }

    pub(super) fn unit_attack_crit_buff(&mut self, i: usize) {
        let actor = &mut self.actors[i];
        let unit = actor.op.clone().unwrap();
        for talent in &unit.talents {
            if let Some(atk_pct) = talent.attack_crit_buff(actor.active, &mut self.rng) {
                let mut buff = Buff::new("vigna:proc", json!({"atkPct": atk_pct}));
                buff.left = 0.1;
                actor.put(buff);
            }
        }
    }

    pub(super) fn unit_clear_attack_crit_buff(&mut self, i: usize) {
        let actor = &mut self.actors[i];
        if actor.buffs.iter().any(|buff| buff.key == "vigna:proc") {
            actor.remove("vigna:proc");
        }
    }

    pub(super) fn unit_attack_scale(&mut self, i: usize, j: usize, impact: UnitImpact) -> f64 {
        let source = &self.actors[i];
        let Some(c) = &source.op else {
            return 1.0;
        };
        let Some(scale) = c.profile.ranged_scale else {
            let target = &self.actors[j];
            let mut scale = if target.is_enemy() && target.is_flying() {
                c.profile.fly_scale
            } else {
                1.0
            };
            if target.blocker.is_some() {
                scale *= c.profile.blocked_scale;
            }
            if let Some((grid, bonus)) = &c.profile.front_scale {
                if self.inside_range(i, j, grid) {
                    scale *= bonus;
                }
            }
            if target.blocker != Some(i) {
                scale *= c.profile.unblocked_scale;
            }
            if let Some((chance, critical)) = c.profile.impact_critical {
                if target.alive && self.rng.draw() < chance {
                    scale *= critical;
                }
            }
            return scale;
        };
        if self.actors[j].blocker == Some(i)
            || self.inside_range(i, j, &[[0, 0], [0, 1]])
            || c.skill.as_ref().is_some_and(|k| {
                k.attack.ignore_ranged_scale
                    && if k.attack.ranged_scale_at_launch {
                        impact.skill
                    } else {
                        source.active
                    }
            })
        {
            1.0
        } else {
            scale
        }
    }
}

pub(super) fn install(h: &mut hooks::Hooks) {
    hooks::attack_events::install(h);
    // Heal multipliers apply at ordinary priority. The barrier handler runs at -100, so the overflow it
    // converts already includes them.
    h.on_heal.on(0, false, Battle::scale_skill_heal);
    h.on_heal.on(-100, false, Battle::pour_heal_barrier);
    h.on_ally_death.on(0, false, Battle::unit_death);
    h.on_attack_hit.on(0, false, Battle::unit_after_hit);
    h.on_skill_open.on(0, false, |b, i, k| {
        b.unit_skill_started(i, k);
    });
    h.on_skill_tick.on(0, false, Battle::unit_skill_tick);
}
