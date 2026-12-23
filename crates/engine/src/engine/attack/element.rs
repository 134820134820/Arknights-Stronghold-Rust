use super::super::*;

const BURN_BURST: &str = "burnBurst";
const RAMPAGE_BURST: &str = "rampageBurst";

#[derive(Debug)]
struct BurstCredit(Option<usize>);

#[derive(Debug)]
struct Rampage {
    damage: f64,
    credit: Option<usize>,
}

#[derive(Debug, Default)]
struct Gauges {
    neural: f64,
    erosion: f64,
    necrosis: f64,
    apoptosis: f64,
    rampage: f64,
    pending: bool,
}

impl Gauges {
    fn largest(&self, burn: f64) -> f64 {
        burn.max(self.neural)
            .max(self.necrosis)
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
        match element {
            "burn" => self.burn,
            "apoptosis" => self.content.get::<Gauges>().map_or(0., |g| g.apoptosis),
            "neural" => self.content.get::<Gauges>().map_or(0., |g| g.neural),
            "erosion" => self.content.get::<Gauges>().map_or(0., |g| g.erosion),
            "necrosis" => self.content.get::<Gauges>().map_or(0., |g| g.necrosis),
            "rampage" => self.content.get::<Gauges>().map_or(0., |g| g.rampage),
            _ => 0.,
        }
    }

    pub fn element_total(&self) -> f64 {
        let Some(g) = self.content.get::<Gauges>() else {
            return self.burn;
        };
        self.burn + g.neural + g.necrosis + g.apoptosis + g.erosion + g.rampage
    }

    pub fn largest_gauge(&self) -> f64 {
        self.content
            .get::<Gauges>()
            .map_or(self.burn.max(0.), |g| g.largest(self.burn))
    }

    /// The element injury a heal can treat: the largest single gauge, or none while the unit recovers from
    /// a burst.
    pub fn healable_element_injury(&self) -> f64 {
        if self.flag(Flag::BurstLock) {
            return 0.;
        }
        match self.content.get::<Gauges>() {
            Some(g) if g.pending => 0.,
            Some(g) => g.largest(self.burn),
            None => self.burn.max(0.),
        }
    }

    pub fn reset_element_gauges(&mut self) {
        self.burn = 0.;
        if let Some(g) = self.fields.content.get_mut::<Gauges>() {
            g.neural = 0.;
            g.erosion = 0.;
            g.necrosis = 0.;
            g.apoptosis = 0.;
            g.rampage = 0.;
        }
    }

    pub fn in_burn_burst(&self) -> bool {
        self.buffs.iter().any(|buff| buff.key == BURN_BURST)
    }

    pub fn in_rampage_burst(&self) -> bool {
        self.buffs.iter().any(|buff| buff.key == RAMPAGE_BURST)
    }

    fn burst_locked(&self) -> bool {
        if self.content.get::<Gauges>().is_some_and(|g| g.pending) {
            return true;
        }
        self.flag(Flag::BurstLock)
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
    }

    pub fn heal_element(&mut self, target: usize, amount: f64, element: Option<&str>) -> f64 {
        let a = &mut self.actors[target];
        if a.content.get::<Gauges>().is_some_and(|g| g.pending) {
            return 0.;
        }
        if a.flag(Flag::BurstLock) || !(amount > 0.) {
            return 0.;
        }
        let mut removed = 0.;
        let mut reduce = |name: &str, value: &mut f64| {
            if element.is_none_or(|kind| kind == name) {
                let delta = value.min(amount);
                *value -= delta;
                removed += delta;
            }
        };
        reduce("burn", &mut a.burn);
        if let Some(g) = a.fields.content.get_mut::<Gauges>() {
            reduce("neural", &mut g.neural);
            reduce("necrosis", &mut g.necrosis);
            reduce("apoptosis", &mut g.apoptosis);
            reduce("erosion", &mut g.erosion);
            reduce("rampage", &mut g.rampage);
        }
        removed
    }

    fn apoptosis_burst(&mut self, target: usize, credit: Option<usize>) {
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
        // The burst itself has no source, so kill credit is stored separately.
        self.actors[target]
            .fields
            .content
            .insert(BurstCredit(credit));
        let mut ticker = BuffTicker {
            interval: 1.,
            acc: 0.,
            data: 0.,
            tick: Self::apoptosis_tick,
        };
        if enemy {
            // A burst can precede this frame's buff pass. Arm only the original
            // lock on the next frame, before that pass advances it by DT.
            let seq = self.actors[target].assign_buff_seq(&mut lock);
            ticker.acc = 1. - DT;
            self.after_effect(DT, false, move |b| {
                if let Some(lock) = b.actors[target]
                    .fields
                    .buffs
                    .iter_mut()
                    .find(|f| f.seq == seq)
                {
                    lock.ticker = Some(ticker);
                }
            });
        } else {
            lock.ticker = Some(ticker);
        }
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
        let mut d = DamageEvent::new(None, kind, amount);
        d.credit = self.actors[target]
            .content
            .get::<BurstCredit>()
            .and_then(|c| c.0);
        d.element = Some("apoptosis");
        d.attack_type = AttackType::Buff;
        d.tags = vec!["burst", "apoptosis", "dot"];
        d.no_sp = true;
        self.deal_damage(target, d);
    }

    fn necrosis_burst(&mut self, target: usize, credit: Option<usize>) {
        // Necrosis burst: ATK -20% and 100 damage per second for 12 s, with the gauge locked meanwhile.
        let mut lock = Buff::new("necrosisBurst", json!({"atkMul": 0.8}));
        lock.flags = json!({"burstLock": true});
        lock.left = 12.;
        lock.ticker = Some(BuffTicker {
            interval: 1.,
            acc: 0.,
            data: 100., // Damage per second.
            tick: Self::necrosis_tick,
        });
        self.actors[target]
            .fields
            .content
            .insert(BurstCredit(credit));
        self.actors[target].put(lock);
    }

    fn necrosis_tick(&mut self, target: usize, buff: &Buff) {
        let Some(ticker) = buff.ticker else { return };
        let mut damage = DamageEvent::new(None, DamageType::True, ticker.data);
        damage.credit = self.actors[target]
            .content
            .get::<BurstCredit>()
            .and_then(|c| c.0);
        damage.attack_type = AttackType::Buff;
        damage.tags = vec!["burst", "necrosis"];
        self.deal_damage(target, damage);
    }

    // The rampage burst: attack speed up and true damage every second for 15 s, during which the gauge is locked.
    fn rampage_burst(&mut self, target: usize, credit: Option<usize>) {
        let enemy = self.actors[target].is_enemy_entity();
        let mut lock = Buff::new(RAMPAGE_BURST, json!({"aspd": if enemy {20} else {50}}));
        lock.flags = json!({"burstLock": true});
        lock.left = 15.;
        lock.ticker = Some(BuffTicker {
            interval: 1.,
            acc: 0.,
            data: 0.,
            tick: Self::rampage_tick,
        });
        let actor = &mut self.actors[target];
        let install = !enemy && actor.content.get::<Rampage>().is_none();
        actor.fields.content.insert(Rampage {
            damage: if enemy { 160. } else { 100. },
            credit,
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
                .on_skill_start
                .on_owned(target, 0, false, |b, i, _| {
                    if b.hook_owner() == Some(i) {
                        b.rampage_ability(i);
                    }
                });
        }
    }

    fn rampage_ability(&mut self, i: usize) {
        let a = &mut self.actors[i];
        if !a.is_enemy_entity() && a.in_rampage_burst() {
            if let Some(state) = a.fields.content.get_mut::<Rampage>() {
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
            let mut damage = DamageEvent::new(None, DamageType::Elemental, state.damage);
            damage.element = Some("rampage");
            damage.attack_type = AttackType::Buff;
            damage.tags = vec!["burst", "rampage", "dot"];
            damage.no_sp = true;
            damage
        } else {
            let mut damage = DamageEvent::new(None, DamageType::True, state.damage);
            damage.attack_type = AttackType::Normal;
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
            "burn" | "neural" | "apoptosis" | "erosion" | "necrosis" | "rampage"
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
        match element {
            "apoptosis" => t.fields.content.get_or_default::<Gauges>().apoptosis = fill,
            "neural" => t.fields.content.get_or_default::<Gauges>().neural = fill,
            "erosion" => t.fields.content.get_or_default::<Gauges>().erosion = fill,
            "necrosis" => t.fields.content.get_or_default::<Gauges>().necrosis = fill,
            "rampage" => t.fields.content.get_or_default::<Gauges>().rampage = fill,
            _ => t.burn = fill,
        }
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
        t.fields.content.get_or_default::<Gauges>().pending = true;
        self.notify_element_burst(event.source, event.credit, target, element);
        if self.actors[target].alive && element == "rampage" {
            self.rampage_burst(target, event.credit);
        } else if self.actors[target].alive && element == "apoptosis" {
            self.apoptosis_burst(target, event.credit);
        } else if self.actors[target].alive && element == "necrosis" {
            self.necrosis_burst(target, event.credit);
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
                let mut hit = DamageEvent::new(None, kind, damage);
                hit.credit = event.credit;
                hit.tags = vec!["burst", element];
                hit.element = Some(element);
                self.deal_damage(target, hit);
            }
        } else {
            self.actors[target].reset_element_gauges();
        }
        self.actors[target]
            .fields
            .content
            .get_or_default::<Gauges>()
            .pending = false;
    }
}

#[test]
fn element_priority_uses_the_largest_healable_gauge() {
    let mut a = Actor {
        burn: 2.,
        ..Default::default()
    };
    assert_eq!(a.healable_element_injury(), 2.);
    let g = a.fields.content.get_or_default::<Gauges>();
    g.neural = 3.;
    g.erosion = 4.;
    g.necrosis = 5.;
    g.apoptosis = 6.;
    g.rampage = 7.;
    assert_eq!(a.element_total(), 27.);
    assert_eq!(a.healable_element_injury(), 7.);
    a.fields.content.get_or_default::<Gauges>().pending = true;
    assert_eq!(a.largest_gauge(), 7.);
    assert_eq!(a.healable_element_injury(), 0.);
    a.reset_element_gauges();
    assert_eq!(a.element_total(), 0.);
}
