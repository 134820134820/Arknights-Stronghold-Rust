use super::super::*;

const BURN_BURST: &str = "burnBurst";
const RAMPAGE_BURST: &str = "rampageBurst";

impl DamageEvent {
    pub fn buildup(source: usize, element: &'static str, amount: f64) -> Self {
        let mut hit = Self::classified(
            Some(source), DamageType::Element, amount, DamagePath::NotApplicable, AttackType::None,
        );
        hit.element = Some(element);
        hit
    }
}

impl hooks::DamageOutputEvent {
    pub fn add_element(&mut self, owner: usize, element: &'static str, ratio: f64, tag: &'static str) {
        self.from_unit(owner, 0, false, move |b, i, j, _, _| {
            if b.actors[j].is_enemy() {
                b.add_element(i, j, element, ratio, vec![tag]);
            }
        });
    }
}

impl hooks::DamageLandingEvent {
    pub fn ally_element(
        &mut self, owner: usize, kind: DamageType, element: &'static str, ratio: f64, tag: &'static str,
        covers: impl Fn(&Battle, usize, usize, &DamageEvent) -> bool + 'static,
    ) {
        self.on_owned(owner, 0, false, move |b, j, hit, _| {
            let Some(i) = hit.source else { return };
            let a = &b.actors[owner];
            if hit.kind == kind && i != owner && !b.actors[i].is_enemy() && b.actors[j].is_enemy()
                && a.active && a.alive && !a.hidden && !a.spell_pending() && covers(b, i, j, hit)
            {
                b.add_element(owner, j, element, ratio, vec!["skill", tag]);
            }
        });
    }
}

impl Battle {
    pub fn add_element(&mut self, i: usize, j: usize, element: &'static str, ratio: f64, tags: Vec<&'static str>) {
        if ratio > 0. {
            let mut hit = DamageEvent::buildup(i, element, self.actors[i].attack() * ratio);
            hit.tags = tags;
            self.apply_gauge(j, hit);
        }
    }
}

#[derive(Debug)]
struct BurstCredit(Option<usize>);

#[derive(Debug)]
struct Rampage {
    damage: f64,
    credit: Option<usize>,
    /// When an ability last raised `damage`.
    ability_tick: Option<u32>,
}

/// The element injury of one actor, per element.
#[derive(Debug, Default)]
pub(in crate::engine) struct Gauges {
    burn: f64,
    neural: f64,
    erosion: f64,
    apoptosis: f64,
    rampage: f64,
    /// A gauge is full and its burst is being resolved.
    pending: bool,
}

impl Gauges {
    fn get(&self, element: &str) -> f64 {
        match element {
            "burn" => self.burn,
            "apoptosis" => self.apoptosis,
            "neural" => self.neural,
            "erosion" => self.erosion,
            "rampage" => self.rampage,
            _ => 0.,
        }
    }

    fn total(&self) -> f64 {
        self.burn + self.neural + self.apoptosis + self.erosion + self.rampage
    }

    fn largest(&self) -> f64 {
        self.burn
            .max(0.)
            .max(self.neural)
            .max(self.apoptosis)
            .max(self.erosion)
            .max(self.rampage)
    }
}

impl Actor {
    // A summoned enemy keeps the enemy element rules on either side.
    fn is_enemy_entity(&self) -> bool {
        self.is_enemy() || self.key().starts_with("enemy_")
    }

    pub fn element_gauge(&self, element: &str) -> f64 {
        self.gauges.get(element)
    }

    pub fn element_total(&self) -> f64 {
        self.gauges.total()
    }

    pub fn largest_gauge(&self) -> f64 {
        self.gauges.largest()
    }

    /// The element injury a heal can treat: the largest single gauge, or none while the unit recovers from
    /// a burst.
    pub fn healable_element_injury(&self) -> f64 {
        if self.gauges.pending || self.flag(Flag::BurstLock) {
            0.
        } else {
            self.gauges.largest()
        }
    }

    /// Change the gauges; whether the unit is injured at all is part of the battle's revision (see `presence`).
    pub(in crate::engine) fn edit_gauges<T>(&mut self, edit: impl FnOnce(&mut Gauges) -> T) -> T {
        let injured = self.gauges.total() > 0.;
        let out = edit(&mut self.gauges);
        if (self.gauges.total() > 0.) != injured {
            self.buff_seq.bump(self.is_enemy());
        }
        out
    }

    pub fn reset_element_gauges(&mut self) {
        self.edit_gauges(|g| *g = Gauges { pending: g.pending, ..Gauges::default() });
    }

    pub fn in_burn_burst(&self) -> bool {
        self.buffs.iter().any(|buff| buff.key == BURN_BURST)
    }

    pub fn in_rampage_burst(&self) -> bool {
        self.buffs.iter().any(|buff| buff.key == RAMPAGE_BURST)
    }

    fn burst_locked(&self) -> bool {
        self.gauges.pending || self.flag(Flag::BurstLock)
    }
}

impl Battle {
    pub fn needs_element_heal(&self, healer: usize, target: usize) -> bool {
        let a = &self.actors[target];
        a.alive
            && !a.hidden
            && !a.device
            && !a.is_enemy()
            && a.healable_element_injury() > 0.
            && (healer == target
                || !((a.flag(Flag::NoHeal) && !a.heals_through(healer))
                    || a.op.as_ref().is_some_and(|c| c.profile.no_heal)))
            && !a.heal_free_for(healer)
    }

    pub fn heal_element(&mut self, target: usize, amount: f64, element: Option<&str>) -> f64 {
        let a = &mut self.actors[target];
        if a.gauges.pending || !(amount > 0.) || !(a.gauges.total() > 0.) || a.flag(Flag::BurstLock) {
            return 0.;
        }
        a.edit_gauges(|g| {
            let mut removed = 0.;
            for (name, value) in [
                ("burn", &mut g.burn),
                ("neural", &mut g.neural),
                ("apoptosis", &mut g.apoptosis),
                ("erosion", &mut g.erosion),
                ("rampage", &mut g.rampage),
            ] {
                if element.is_none_or(|kind| kind == name) {
                    let delta = value.min(amount);
                    *value -= delta;
                    removed += delta;
                }
            }
            removed
        })
    }

    fn apoptosis_burst(&mut self, target: usize, credit: Option<usize>) {
        let dt = self.dt();
        let enemy = self.actors[target].is_enemy_entity();
        let mut lock = Buff::new(
            "apoptosisBurst",
            if enemy {
                json!({"atkMul":0.5})
            } else {
                Value::Null
            },
        );
        lock.flags = if enemy {
            json!({"burstLock":true})
        } else {
            json!({"burstLock":true,"noSp":true,"silence":true})
        };
        lock.left = 15.;
        self.actors[target]
            .fields
            .content
            .insert(BurstCredit(credit));
        // The periodic damage and SP loss first come on the next frame. A burst can precede this frame's buff pass: arm
        // only this lock on the next frame, before that pass advances it.
        let seq = self.actors[target].assign_buff_seq(&mut lock);
        self.after_effect(self.dt(), false, move |b| {
            if let Some(lock) = b.actors[target]
                .fields
                .buffs
                .iter_mut()
                .find(|f| f.seq == seq)
            {
                lock.ticker = Some(Cadence::new(1., First::After(dt)).ticker(0., Self::apoptosis_tick));
            }
        });
        self.actors[target].put(lock);
    }

    fn apoptosis_tick(&mut self, target: usize, buff: &Buff) {
        let a = &mut self.actors[target];
        let (kind, amount) = if a.is_enemy_entity() {
            if let Some(mut current) = a.buffs.iter().find(|b| b.seq == buff.seq).cloned() {
                current.mods = json!({"atkMul":1. - 0.5 * buff.left.max(0.) / 15.}).into();
                a.put(current);
            }
            (DamageType::Elemental, 800.)
        } else {
            if let Some(unit) = a.op.clone()
                && let Some(skill) = unit.skill.as_ref()
            {
                let total = a.total_skill_points(skill);
                if total > 0. {
                    self.set_total_skill_points(target, skill, (total - 1.).max(0.));
                }
            }
            (DamageType::Arts, 100.)
        };
        let mut d = DamageEvent::classified(None, kind, amount, DamagePath::NotApplicable, AttackType::Buff);
        d.credit = self.actors[target]
            .content
            .get::<BurstCredit>()
            .and_then(|c| c.0);
        d.element = Some("apoptosis");
        d.tags = vec!["burst", "apoptosis", "dot"];
        d.no_sp = true;
        self.deal_damage(target, d);
    }

    fn rampage_burst(&mut self, target: usize, credit: Option<usize>) {
        let enemy = self.actors[target].is_enemy_entity();
        let mut lock = Buff::new(RAMPAGE_BURST, json!({"aspd": if enemy {20} else {50}}));
        lock.flags = json!({"burstLock": true});
        lock.left = 15.;
        lock.ticker = Some(Cadence::delayed(1.).ticker(0., Self::rampage_tick));
        let actor = &mut self.actors[target];
        let install = !enemy && actor.content.get::<Rampage>().is_none();
        actor.fields.content.insert(Rampage {
            damage: if enemy { 160. } else { 100. },
            credit,
            ability_tick: None,
        });
        actor.put(lock);
        // Attack volleys and active casts count as the ability events.
        if install {
            self.hooks_mut()
                .on_attack
                .on_owned(target, 0, false, |b, i, _, _, _| {
                    if b.hook_owner() == Some(i) {
                        b.rampage_ability(i);
                    }
                });
            self.hooks_mut()
                .on_skill_spell
                .on_owned(target, 0, false, |b, i, skill| {
                    if b.hook_owner() == Some(i) && !skill.cast_event_only {
                        b.rampage_ability(i);
                    }
                });
        }
    }

    fn rampage_ability(&mut self, i: usize) {
        let tick = self.tick;
        let a = &mut self.actors[i];
        if !a.is_enemy_entity() && a.in_rampage_burst() {
            // a skill's spell that is itself an attack is one ability
            if let Some(state) = a.fields.content.get_mut::<Rampage>()
                && state.ability_tick.replace(tick) != Some(tick)
            {
                state.damage = (state.damage + 50.).min(600.);
            }
        }
    }

    fn rampage_tick(&mut self, target: usize, _: &Buff) {
        let actor = &mut self.actors[target];
        let enemy = actor.is_enemy_entity();
        let state = actor.fields.content.get_mut::<Rampage>().unwrap();
        if enemy {
            state.damage += 130.;
        }
        // On an enemy the rampage burst is elemental damage over time and gives no SP. On an operator it is
        // plain true damage: it charges 受击 SP and does not count as damage over time.
        let mut damage = if enemy {
            let mut damage = DamageEvent::classified(
                None, DamageType::Elemental, state.damage,
                DamagePath::NotApplicable,
                AttackType::Buff,
            );
            damage.element = Some("rampage");
            damage.tags = vec!["burst", "rampage", "dot"];
            damage.no_sp = true;
            damage
        } else {
            let mut damage = DamageEvent::classified(
                None, DamageType::True, state.damage,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            damage.tags = vec!["burst", "rampage"];
            damage
        };
        damage.credit = state.credit;
        self.deal_damage(target, damage);
    }

    pub fn apply_palsy(&mut self, source: Option<usize>, target: usize, stacks: usize) {
        let mut event = StatusEvent::new(Status::Palsy, f64::INFINITY);
        event.value = Some(stacks as f64);
        self.apply_status(source, target, event);
    }

    pub(in crate::engine) fn stack_palsy(
        &mut self,
        source: Option<usize>,
        target: usize,
        event: &StatusEvent,
    ) {
        let a = &mut self.actors[target];
        let stacks = event.value.filter(|n| n.is_finite()).unwrap_or(1.) as usize;
        let stacks = stacks.clamp(1, 3);
        if let Some(b) = a.fields.buffs.iter_mut().find(|b| b.key == "palsy") {
            b.stacks = (b.stacks + stacks).min(3);
            b.left = event.duration;
        } else {
            let mut b = Buff::new("palsy", Value::Null);
            b.stacks = stacks;
            b.left = event.duration;
            b.catalogue_status = true;
            b.source = source;
            b.ticker = Some(Self::palsy_ticker());
            a.put(b);
        }
    }

    pub(in crate::engine) fn apply_gauge(&mut self, target: usize, mut event: DamageEvent) {
        let Some(element) = event.element else { return };
        if !matches!(
            element,
            "burn" | "neural" | "apoptosis" | "erosion" | "rampage"
        ) {
            self.fault
                .get_or_insert_with(|| format!("unsupported element gauge {element}"));
            return;
        }
        let t = &self.actors[target];
        if t.hidden || !self.has_hp(target) {
            return;
        }
        if t.flag(Flag::Invulnerable)
            || self.sleep_blocks(target, &event)
            || self.liftoff_evades(target, &event)
            || t.burst_locked()
        {
            return;
        }
        if t.op.as_ref().is_some_and(|op| op.elemental_hit_immune) {
            event.cancel = true;
        }
        self.on_element_hit(target, &mut event);
        let t = &self.actors[target];
        if event.cancel || !t.alive || t.hidden || t.burst_locked() {
            return;
        }
        if event.kind != DamageType::Element {
            self.deal_damage(target, event);
            return;
        }
        let res = t.enemy.as_ref().map_or(0., |e| e.ep_resistance);
        let amount = event.amount
            * event.multiplier
            * (t.mul(Attr::ElemTakenMul) * (1. - (res / 100.).clamp(0., 1.)).max(0.05));
        if !amount.is_finite() || amount <= 0. {
            return;
        }
        let max = if t.enemy.as_ref().is_some_and(|e| e.rank == "BOSS") {
            2000.
        } else {
            1000.
        };
        let before = t.element_gauge(element);
        let fill = (before + amount).min(max);
        let t = &mut self.actors[target];
        t.edit_gauges(|g| {
            *match element {
                "apoptosis" => &mut g.apoptosis,
                "neural" => &mut g.neural,
                "erosion" => &mut g.erosion,
                "rampage" => &mut g.rampage,
                _ => &mut g.burn,
            } = fill;
        });
        self.on_modifier_applied(
            event.source,
            event.credit,
            target,
            amount,
            &hooks::AppliedModifier::Element {
                damage: &event,
                gauge_added: fill - before,
            },
        );
        self.notify_gauge_damage(target, &event, amount);
        let t = &mut self.actors[target];
        if t.element_gauge(element) < max || !t.alive || t.burst_locked() {
            return;
        }
        t.gauges.pending = true;
        self.notify_element_burst(event.source, event.credit, target, element);
        if self.actors[target].alive && element == "rampage" {
            self.rampage_burst(target, event.credit);
        } else if self.actors[target].alive && element == "apoptosis" {
            self.apoptosis_burst(target, event.credit);
        } else if self.actors[target].alive {
            let enemy = self.actors[target].is_enemy_entity();
            let mut lock = match element {
                "burn" => Buff::new(BURN_BURST, json!({"resFlat":-20})),
                "erosion" => Buff::new("erosionBurst", Value::Null),
                _ => Buff::new("neuralBurst", Value::Null),
            };
            lock.flags = json!({"burstLock":true});
            lock.left = if element == "erosion" && enemy {
                8.
            } else {
                10.
            };
            self.actors[target].put(lock);
            if element == "erosion" {
                let a = &mut self.actors[target];
                if let Some(down) = a.fields.buffs.iter_mut().find(|b| b.key == "erosionDown") {
                    down.stacks = (down.stacks + 1).min(1_000_000);
                    a.recalc();
                } else {
                    let flat = if enemy { -120 } else { -100 };
                    a.put(Buff::new("erosionDown", json!({"defFlat": flat})));
                }
            }
            let (kind, damage) = match (element, enemy) {
                ("neural", true) => {
                    self.apply_palsy(event.source, target, 3);
                    (DamageType::Elemental, 6000.)
                }
                ("neural", false) => {
                    let mut stun = StatusEvent::new(Status::Stun, 10.);
                    stun.force = true;
                    self.apply_status(event.source, target, stun);
                    (DamageType::True, 1000.)
                }
                ("erosion", true) => (DamageType::Elemental, 5000.),
                ("erosion", false) => (DamageType::Phys, 800.),
                (_, true) => (DamageType::Elemental, 7000.),
                (_, false) => (DamageType::Arts, 1200.),
            };
            if self.actors[target].alive {
                let mut hit = element_burst(element, enemy, kind, damage);
                hit.credit = event.credit;
                hit.tags = vec!["burst", element];
                hit.element = Some(element);
                self.deal_damage(target, hit);
            }
        } else {
            self.actors[target].reset_element_gauges();
        }
        self.actors[target].gauges.pending = false;
    }
}

#[test]
fn element_priority_uses_the_largest_healable_gauge() {
    let mut a = Actor::default();
    a.gauges.burn = 2.;
    assert_eq!(a.healable_element_injury(), 2.);
    let g = &mut a.gauges;
    g.neural = 3.;
    g.erosion = 4.;
    g.apoptosis = 6.;
    g.rampage = 7.;
    assert_eq!(a.element_total(), 22.);
    assert_eq!(a.healable_element_injury(), 7.);
    a.gauges.pending = true;
    assert_eq!(a.largest_gauge(), 7.);
    assert_eq!(a.healable_element_injury(), 0.);
    a.reset_element_gauges();
    assert_eq!(a.element_total(), 0.);
}

fn element_burst(element: &str, enemy: bool, kind: DamageType, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        None,
        kind,
        amount,
        DamagePath::NotApplicable,
        if element == "neural" && !enemy {
            AttackType::None
        } else {
            AttackType::Normal
        },
    )
}

#[test]
fn element_burst_classification() {
    let hit = element_burst("neural", false, DamageType::True, 10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::NotApplicable, AttackType::None),
    );
    let enemy = element_burst("neural", true, DamageType::Elemental, 10.);
    assert_eq!(enemy.attack_type, AttackType::Normal);
    let fire = element_burst("burn", false, DamageType::Arts, 10.);
    assert_eq!(fire.attack_type, AttackType::Normal);
}
