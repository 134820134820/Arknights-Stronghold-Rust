use super::*;

/// Eligibility for a content-triggered cast.
#[derive(Clone, Copy)]
pub enum SkillActivation {
    DefaultTrigger,
    /// Forced cast uses stored charges and bypasses the automatic-operation cooldown.
    StoredCharge,
    Explicit,
    /// A beforeAttack cast may bypass silence while respecting the operation cooldown.
    IgnoreSilence,
    Prepare(fn(&mut Actor) -> bool),
    Remote,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SkillEndMode {
    Normal,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpSource {
    Time,
    Attack,
    Hurt,
    Init,
    Talent,
    Skill,
    Trait,
    Module,
    Bond,
    Item,
    Garrison,
    Device,
    Refund,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpGainOptions {
    pub ignore_lock: bool,
    pub silent: bool,
}

impl SpGainOptions {
    pub const IGNORE_LOCK: Self = Self {
        ignore_lock: true,
        silent: false,
    };
}

impl Actor {
    pub(super) fn has_held_talents(&self) -> bool {
        self.op.as_ref().is_some_and(|op| {
            op.talents
                .iter()
                .any(|talent| talent.held_buff_key().is_some())
        })
    }

    pub(super) fn total_skill_points(&self, skill: &SkillContent) -> f64 {
        if skill.kind == SkillKind::Passive {
            return 0.;
        }
        let cost = self.sp_cost(skill);
        if self.charges >= skill.charges {
            skill.charges as f64 * cost
        } else {
            self.charges as f64 * cost + self.sp
        }
    }

    pub fn skill_point_ratio(&self) -> f64 {
        let Some(skill) = self.skill_definition() else {
            return 0.;
        };
        let capacity = skill.charges as f64 * self.sp_cost(skill);
        if capacity > 0. {
            self.total_skill_points(skill) / capacity
        } else {
            0.
        }
    }

    /// Replace the active cast timer. None keeps the cast active without a time limit.
    pub fn set_skill_time_left(&mut self, duration: Option<f64>) {
        self.fields.time_left = duration.map_or(f64::INFINITY, |duration| duration.max(0.01));
    }

    /// Keep a stopped cast active for a content-managed continuation.
    pub fn resume_skill_without_events(&mut self) {
        self.fields.active = true;
    }

    /// Subtract time from a content-managed clock, retaining the exact remaining duration.
    pub fn elapse_skill_time(&mut self, seconds: f64) {
        self.fields.time_left -= seconds;
    }
}

impl Battle {
    // tier1.js toggleBuff installs these checks in kit order.
    pub(super) fn install_held_talents(&mut self, i: usize) {
        if !self.actors[i].has_held_talents() {
            return;
        }
        self.hooks
            .on_deploy
            .on_owned(i, 0, false, |b, deployed, _| {
                if b.hook_owner() == Some(deployed) {
                    b.refresh_held_talents(deployed);
                }
            });
        self.hooks.on_battle_start.on_owned(i, 0, false, |b| {
            b.refresh_held_talents(b.hook_owner().unwrap());
        });
        self.hooks.on_tick.on_owned(i, 0, false, |b, _| {
            b.refresh_held_talents(b.hook_owner().unwrap());
        });
    }

    fn refresh_held_talents(&mut self, i: usize) {
        let actor = &self.actors[i];
        if !actor.alive || (i >= self.n_ops && !actor.is_operator()) {
            return;
        }
        let c = actor.op.clone().unwrap();
        for talent in &c.talents {
            let Some(key) = talent.held_buff_key() else {
                continue;
            };
            let u = &mut self.actors[i];
            let on = match talent {
                Talent::WhileBlocking { .. } | Talent::DefWhileBlocking { .. } => {
                    !u.held.is_empty()
                }
                Talent::AspdWhileUnblocked { .. } => u.held.is_empty(),
                _ => true,
            };
            let present = u.buffs.iter().any(|b| b.key == key);
            if on && !present {
                let m = match talent {
                    Talent::WhileDeployed { mods: m, .. }
                    | Talent::WhileBlocking { mods: m, .. } => mods(m),
                    Talent::AspdWhileUnblocked { aspd, .. } => json!({"aspd":aspd}),
                    Talent::DefWhileBlocking { percent, .. } => json!({"defPct":percent}),
                    _ => unreachable!(),
                };
                u.put(Buff::new(key, m));
            } else if !on && present {
                u.remove(key);
            }
        }
    }

    pub(super) fn pulse_talent_auras(&mut self, i: usize) {
        let actor = &self.actors[i];
        if !actor.alive || (i >= self.n_ops && !actor.is_operator()) {
            return;
        }
        let c = actor.op.clone().unwrap();
        for t in &c.talents {
            for j in 0..self.actors.len() {
                if !self.actors[j].alive || self.actors[j].op.is_none() {
                    continue;
                }
                let a = &self.actors[j];
                if let Talent::ProtectAura { .. } = t {
                    // alliesInGridOf checks the tile before reading target stats.
                    if !a.hidden
                        && !a.device
                        && self.body_in_keys(j, &self.actors[i].range_keys)
                        && (j == i || !a.is_isolated())
                        && let Some((value, m)) = t.protect_aura(a.hp_ratio())
                    {
                        self.apply_strongest(j, "protect", 0.75, value, mods(&m), Some(i));
                    }
                    continue;
                }
                let data = match t {
                    Talent::DefenseAura {
                        key,
                        range,
                        defense,
                    } if i != j
                        && matches!(
                            a.op.as_ref().unwrap().profession.as_str(),
                            "PIONEER" | "WARRIOR"
                        )
                        && self.inside_range(i, j, range) =>
                    {
                        Some((key.as_str(), json!({"defFlat":defense}), 0.6))
                    }
                    Talent::SkillDefenseAura {
                        key,
                        range,
                        percent,
                    } if i != j && self.actors[i].active && self.inside_range(i, j, range) => {
                        Some((key.as_str(), json!({"defPct":percent}), 0.6))
                    }
                    _ => None,
                };
                if let Some((key, m, duration)) = data {
                    let mut b = Buff::new(key, m);
                    b.left = duration;
                    b.source = Some(i);
                    self.actors[j].put(b);
                }
            }
        }
    }

    pub fn gain_skill_points(
        &mut self,
        i: usize,
        mut amount: f64,
        source: SpSource,
        options: SpGainOptions,
    ) -> f64 {
        let a = &self.actors[i];
        let Some(content) = a.op.clone() else {
            return 0.;
        };
        let Some(skill) = &content.skill else {
            return 0.;
        };
        let locked = a.active
            && matches!(
                skill.kind,
                SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
            );
        if skill.kind == SkillKind::Passive || !(amount > 0.) || (!options.ignore_lock && locked) {
            return 0.;
        }
        // SkillRuntime.gainSp reads noSp and the current cost from unit stats.
        if (!options.ignore_lock && a.flag(Flag::NoSp))
            || (a.charges >= skill.charges && a.sp >= a.sp_cost(skill))
        {
            return 0.;
        }
        if !options.silent {
            self.on_sp_gain(i, &mut amount, source, skill);
        }
        let a = &mut self.actors[i];
        let cost = a.sp_cost(skill);
        if !amount.is_finite()
            || amount <= 0.
            || cost <= 0.
            || (a.charges >= skill.charges && a.sp >= cost)
        {
            return 0.;
        }
        if !a.active
            && content
                .sp_recovery_condition
                .is_some_and(|can_recover| !can_recover(&a.content))
        {
            return 0.;
        }
        a.sp += amount;
        a.normalize_sp(skill);
        if a.charges >= skill.charges {
            a.sp = cost;
        }
        amount
    }

    /// SkillRuntime.ready deliberately ignores the automatic-operation cooldown.
    pub fn skill_ready(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.charges > 0
            && a.op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| k.kind != SkillKind::Passive)
    }

    pub fn add_skill_charge(&mut self, i: usize) {
        let a = &mut self.actors[i];
        if a.casting {
            a.cast_refund += 1;
            return;
        }
        if let Some(k) = a.op.as_ref().and_then(|u| u.skill.as_ref()) {
            a.charges = (a.charges + 1).min(k.charges);
            if a.charges == k.charges {
                a.sp = a.sp_cost(k);
            }
        }
    }

    pub fn auto_skill_ready(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.alive
            && !a.hidden
            && a.op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| a.ready(k, self.time(), false))
    }

    /// Debit rounds and optionally publish ammoUsed. The caller determines when the cast ends.
    pub fn spend_skill_ammo(
        &mut self,
        i: usize,
        count: usize,
        announce: Option<&SkillContent>,
    ) -> bool {
        self.actors[i].ammo = self.actors[i].ammo.saturating_sub(count);
        if let Some(skill) = announce {
            self.emit_ammo_used(i, self.actors[i].ammo, skill);
        }
        self.actors[i].ammo == 0
    }

    /// An ammoUsed receipt whose remaining rounds may come from the stopped skill's volley.
    pub fn emit_ammo_used(&mut self, i: usize, left: usize, skill: &SkillContent) {
        self.on_ammo_used(i, left as u32, skill);
    }

    pub fn stop_skill(&mut self, i: usize) {
        let a = &self.actors[i];
        if a.active
            && a.op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| k.kind != SkillKind::Passive)
        {
            self.finish_skill(i, SkillEndMode::Stopped);
        }
    }

    pub fn synced_heal_target(&mut self, healer: usize, target: usize) -> Option<f64> {
        self.needs_ally_heal(healer, target)
            .then(|| self.actors[target].hp_ratio())
    }

    /// Content's call to SkillRuntime.activate after its custom trigger.
    pub fn activate_ready_skill(&mut self, i: usize, mode: SkillActivation) -> bool {
        let Some(content) = self.actors[i].op.clone() else {
            return false;
        };
        let Some(skill) = &content.skill else {
            return false;
        };
        let now = self.time();
        let eligible = match mode {
            SkillActivation::StoredCharge => {
                let actor = &self.actors[i];
                actor.alive
                    && self.skill_ready(i)
                    && !(actor.active
                        && matches!(
                            skill.kind,
                            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                        ))
            }
            SkillActivation::DefaultTrigger => {
                let actor = &self.actors[i];
                actor.skill_trigger(skill).0 == SkillTrigger::Default
                    && actor.alive
                    && !actor.hidden
                    && actor.ready(skill, now, false)
                    && self.default_condition(i, skill, None)
            }
            SkillActivation::Explicit => self.actors[i].ready(skill, now, false),
            SkillActivation::IgnoreSilence => {
                let actor = &self.actors[i];
                actor.alive && !actor.hidden && actor.ready(skill, now, true)
            }
            SkillActivation::Remote => {
                let actor = &self.actors[i];
                actor.alive
                    && actor.can_act()
                    && !actor.flag(Flag::Silence)
                    && actor.charges > 0
                    && !(actor.active
                        && matches!(
                            skill.kind,
                            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                        ))
            }
            SkillActivation::Prepare(prepare) => {
                let actor = &mut self.actors[i];
                actor.charges > 0
                    && !actor.active
                    && prepare(actor)
                    && actor.ready(skill, now, false)
            }
        };
        eligible && self.activate(i, skill)
    }

    pub(super) fn activate(&mut self, i: usize, k: &SkillContent) -> bool {
        if self.actors[i].begin_left > 0. {
            return false;
        }
        if k.requires_free_summon_tile && self.free_summon_tiles(i).next().is_none() {
            return false;
        }
        let mut cancel = false;
        self.on_before_skill_activate(i, k, &mut cancel);
        if cancel {
            return false;
        }
        let u = &mut self.actors[i];
        if k.kind != SkillKind::Passive && u.charges == 0 {
            return false;
        }
        if k.kind != SkillKind::Passive && k.begin_anim > 0. {
            u.begin_left = k.begin_anim;
            u.begin_tick = self.tick;
            self.begin_pending = true;
            return true;
        }
        self.cast_skill(i, k)
    }

    pub(super) fn begin_pass(&mut self) {
        // nothing can be in a begin animation unless one was entered since the last scan found none
        if !self.begin_pending {
            return;
        }
        let dt = super::DT;
        for i in 0..self.actors.len() {
            if self.actors[i].begin_left <= 0. {
                continue;
            }
            let a = &self.actors[i];
            if !a.alive || !a.can_act() {
                self.actors[i].begin_left = 0.;
                continue;
            }
            // entered this tick (a hit, a cast before an attack, the poll): it first runs down on the next one
            if self.actors[i].begin_tick == self.tick {
                continue;
            }
            let left = self.actors[i].begin_left - dt;
            if left > 1e-9 {
                self.actors[i].begin_left = left;
                continue;
            }
            self.actors[i].begin_left = 0.;
            let Some(content) = self.actors[i].op.clone() else {
                continue;
            };
            let Some(k) = content.skill.as_ref() else {
                continue;
            };
            let a = &self.actors[i];
            if a.charges == 0
                || (a.active
                    && matches!(
                        k.kind,
                        SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                    ))
            {
                continue;
            }
            self.cast_skill(i, k);
        }
        // still pending if any unit is in one (entered meanwhile included)
        self.begin_pending = self.actors.iter().any(|a| a.begin_left > 0.);
    }

    fn cast_skill(&mut self, i: usize, k: &SkillContent) -> bool {
        let time = self.time();
        let u = &mut self.actors[i];
        u.skill_casts += 1;
        u.fields.active = true;
        match k.kind {
            SkillKind::Duration => {
                u.fields.time_left = k.duration.max(0.01);
                u.ammo = 0;
            }
            SkillKind::Ammo => {
                u.fields.time_left = if k.duration > 0. {
                    k.duration
                } else {
                    f64::INFINITY
                };
                u.ammo = k.ammo.max(1);
            }
            SkillKind::Toggle => {
                u.fields.time_left = f64::INFINITY;
                u.ammo = 0;
            }
            _ => {}
        }
        // Official polls have their own ten-poll lock; the operation cooldown governs other rules.
        if k.manual
            && k.kind != SkillKind::Passive
            && (self.lead_in == 0. || u.skill_trigger(k).0 != SkillTrigger::Official)
        {
            u.op_ready = time + AUTO_OP_COOLDOWN;
        }
        if !k.mods.is_empty() {
            u.put(Buff::new(&format!("skill:{}", i + 1), mods(&k.mods)));
        }
        if k.range.is_some() || k.range_extend.is_some() || k.no_range_extend {
            self.refresh_range(i);
        }
        {
            let u = &mut self.actors[i];
            u.casting = true;
            u.cast_end = None;
            u.cast_refund = 0;
        }
        self.on_skill_open(i, k);
        for action in &k.start {
            match action {
                SkillStart::ChainRecovery {
                    ratio,
                    duration,
                    heal,
                } => self.recovery_cast(i, *ratio, *duration, *heal),
                SkillStart::RangeArts {
                    range,
                    scale,
                    hits,
                    stun,
                } => {
                    let js = self.enemies_in_grid(
                        i,
                        Some(range),
                        targeting::Aim {
                            can_hit_fly: true,
                            ..Default::default()
                        },
                    );
                    for j in js {
                        for _ in 0..*hits {
                            if self.actors[j].alive {
                                self.damage_non_attack(
                                    i,
                                    j,
                                    DamageType::Arts,
                                    self.actors[i].s.atk * scale,
                                );
                            }
                        }
                        if *stun > 0. && self.actors[j].alive {
                            self.status(i, j, Status::Stun, *stun);
                        }
                    }
                }
                SkillStart::Dp(v) => self.add_dp(i, *v),
                SkillStart::SelfStatus(s) => {
                    self.status(i, i, s.status, s.duration);
                }
                SkillStart::StatusInRange(s) => {
                    let all = targeting::Aim {
                        can_hit_fly: true,
                        ..Default::default()
                    };
                    for j in self.enemies_in_grid(i, None, all) {
                        self.status(i, j, s.status, s.duration);
                    }
                }
                SkillStart::StatusInGrid {
                    status,
                    range,
                    ground_only,
                } => {
                    let aim = targeting::Aim {
                        can_hit_fly: !ground_only,
                        ground_only: *ground_only,
                        ..Default::default()
                    };
                    for j in self.enemies_in_grid(i, Some(range), aim) {
                        self.status(i, j, status.status, status.duration);
                    }
                }
                SkillStart::Spirit(skill) => self.spawn_unit_spirit(i, *skill),
            }
        }
        self.actors[i].casting = false;
        if k.kind != SkillKind::Passive {
            let u = &mut self.actors[i];
            let full = u.charges >= k.charges;
            u.charges = u.charges.saturating_sub(1);
            if k.charges == 1 || full {
                u.sp = 0.;
            }
        }
        if k.kind != SkillKind::Passive && !k.no_events {
            self.on_skill_start(i, k);
        }
        for _ in 0..std::mem::take(&mut self.actors[i].cast_refund) {
            self.add_skill_charge(i);
        }
        if let Some(stopped) = self.actors[i].cast_end.take() {
            self.finish_skill(
                i,
                if stopped {
                    SkillEndMode::Stopped
                } else {
                    SkillEndMode::Normal
                },
            );
        }
        if matches!(k.kind, SkillKind::Instant | SkillKind::Charges) && !k.attack.enabled {
            self.end_skill(i);
            let a = &mut self.actors[i];
            if !a.active && !self.before_attack && a.alive && a.interval() > 0. {
                a.next_cast = time + a.interval();
            }
        }
        true
    }
    /// Keep the active skill's remaining time at or above the supplied duration.
    pub fn hold_active_skill_time(&mut self, i: usize, duration: f64) {
        let actor = &mut self.actors[i];
        if actor.active {
            actor.fields.time_left = actor.time_left.max(duration);
        }
    }

    pub fn end_skill(&mut self, i: usize) {
        self.finish_skill(i, SkillEndMode::Normal);
    }

    fn finish_skill(&mut self, i: usize, mode: SkillEndMode) {
        if !self.actors[i].active {
            return;
        }
        // inside the cast action: after the spend (activate)
        if self.actors[i].casting {
            let a = &mut self.actors[i];
            a.cast_end = a.cast_end.or(Some(mode == SkillEndMode::Stopped));
            return;
        }
        self.actors[i].fields.active = false;
        self.actors[i].fields.time_left = 0.;
        self.actors[i].ammo = 0;
        let cast = self.actors[i].skill_casts;
        if mode == SkillEndMode::Stopped {
            self.on_skill_stopped(i);
            if self.actors[i].active || self.actors[i].skill_casts != cast {
                return;
            }
        }
        self.on_before_skill_cleanup(i);
        if self.actors[i].active || self.actors[i].skill_casts != cast {
            return;
        }
        let c = self.actors[i].op.clone().unwrap();
        let emits = c.skill.as_ref().is_some_and(|k| !k.no_events);
        let mut rng = self.rng;
        let refunds = self.owner_effects(i).and_then(|(effects, local)| {
            effects
                .seat_state
                .get::<SkillEndSp>()
                .filter(|_| emits && self.actors[i].alive && self.actors[i].is_operator())
                .map(|hook| hook.on_skill_end(local, effects.layers.live(&hook.bond), &mut rng))
        });
        self.rng = rng;
        let a = &mut self.actors[i];
        a.remove(&format!("skill:{}", i + 1));
        if c.skill
            .as_ref()
            .is_some_and(|k| k.range.is_some() || k.range_extend.is_some() || k.no_range_extend)
        {
            self.refresh_range(i);
        }
        if let Some(gains) = refunds {
            for sp in gains {
                self.gain_skill_points(i, sp, SpSource::Bond, SpGainOptions::IGNORE_LOCK);
            }
        }
        for t in &c.talents {
            if let Talent::HealOnSkillEnd { ratio } = t {
                self.heal_with_options(i, i, self.actors[i].s.hp * ratio, HealOptions::SELF);
            }
        }
        self.on_skill_end(i, emits);
    }
}
