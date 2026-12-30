// The spider leader and its webs.
use super::*;
use simcore_engine::engine::{EnemyShotTarget, Payload};
use std::collections::BTreeMap;

const WEB: &str = "enemy_9036_acweb";
const WEB_RADIUS: f64 = 0.1;

#[derive(Clone, Debug)]
pub(super) enum Params {
    Leader {
        attack_targets: usize,
        attack_batch: usize,
        evade_step: f64,
        evade_chance: f64,
        evade_time: f64,
        net_start: f64,
        net_period: f64,
        net_targets: usize,
        net_batch: usize,
        web: String,
        poison_damage: f64,
        poison_duration: f64,
        rain: Option<Rain>,
    },
    Web {
        loss: f64,
        taunt: f64,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rain {
    initial: f64,
    cooldown: f64,
    duration: f64,
    interval: f64,
    damage: f64,
    aspd: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let talent = |key, default| input.talent_or(key, default);
    if input.key == WEB {
        return Params::Web {
            loss: talent("Bundling.hp_ratio", 0.04),
            taunt: talent("Bundling.taunt_level", 1.),
        };
    }
    let net = input.skill("Net");
    let rain = input.skill("AcidRain");
    let (start, period) = match (num(net, "cooldown", 0.), num(net, "spCost", 0.)) {
        (cd, _) if cd > 0. => (num(net, "initCooldown", 0.), cd.max(CLIP_FRAME)),
        (_, sp) if sp > 0. => (sp, sp),
        _ => (f64::INFINITY, f64::INFINITY),
    };
    Params::Leader {
        attack_targets: talent("Passive.attack@max_target", 3.) as usize,
        attack_batch: talent("Passive.attack@batch_max_target", 6.) as usize,
        evade_step: talent("Evade.hp_ratio", 0.25),
        evade_chance: talent("Evade.prob", 0.),
        evade_time: talent("Evade.duration", 15.),
        net_start: start,
        net_period: period,
        net_targets: num(&net["bb"], "max_target", 2.) as usize,
        net_batch: num(&net["bb"], "batch_max_target", 4.) as usize,
        web: net["bbStr"]["enemy_key"]
            .as_str()
            .filter(|key| !key.is_empty())
            .unwrap_or(WEB)
            .to_owned(),
        poison_damage: talent("Poison.attack@damage", 0.),
        poison_duration: talent("Poison.attack@duration", 0.),
        rain: (!rain.is_null()).then(|| Rain {
            initial: num(rain, "initCooldown", 0.),
            cooldown: num(rain, "cooldown", 0.).max(CLIP_FRAME),
            duration: num(&rain["bb"], "duration", 25.),
            interval: num(&rain["bb"], "interval", 0.5).max(0.05),
            damage: num(&rain["bb"], "damage", 75.),
            aspd: num(&rain["bb"], "attack_speed", -50.),
        }),
    }
}

#[derive(Debug)]
struct Leader {
    attack: f64,
    action: Option<Action>,
    evade: Beat,
    used_steps: u32,
    net: f64,
    rain: f64,
    rained: bool,
    rain_field: Option<RainField>,
}

#[derive(Debug, Default)]
struct Web {
    summoned_at: Option<f64>,
    elapsed: Beat,
    /// Whom its aura has bound, with the deployment it bound.
    bound: Vec<(usize, u32)>,
}

#[derive(Clone, Copy)]
enum Selection {
    Attack,
    Net,
}

impl Selection {
    fn accepts(self, b: &Battle, i: usize, j: usize) -> bool {
        // The attack and the net never take devices. The net takes operators only.
        b.enemy_can_target(i, j, true)
            && (matches!(self, Self::Attack) || b.actors()[j].is_operator())
    }
}

fn pick_by_hp(
    b: &mut Battle,
    i: usize,
    limit: usize,
    batch: usize,
    selection: Selection,
) -> Vec<usize> {
    let mut by_owner = BTreeMap::<String, Vec<usize>>::new();
    for j in 0..b.actors().len() {
        if selection.accepts(b, i, j) {
            by_owner
                .entry(b.actor_player_id(j).unwrap_or_default().into())
                .or_default()
                .push(j);
        }
    }
    let by_hp = |b: &Battle, left: usize, right: usize| {
        b.actors()[right]
            .hp()
            .total_cmp(&b.actors()[left].hp())
            .then(left.cmp(&right))
    };
    let mut targets = Vec::new();
    for mut group in by_owner.into_values() {
        if matches!(selection, Selection::Net) {
            for j in (1..group.len()).rev() {
                let k = (b.rng_draw() * (j + 1) as f64) as usize;
                group.swap(j, k);
            }
        } else {
            group.sort_by(|&a, &c| by_hp(b, a, c));
        }
        targets.extend(group.into_iter().take(limit));
    }
    if targets.len() > batch {
        targets.sort_by(|&a, &c| by_hp(b, a, c));
        targets.truncate(batch);
    }
    targets
}

fn check_evade(a: &mut Actor, p: &Params) {
    let Params::Leader {
        evade_step,
        evade_chance,
        evade_time,
        ..
    } = p
    else {
        return;
    };
    if *evade_step <= 0. || *evade_chance <= 0. || !a.alive {
        return;
    }
    let hp = a.effective_hp_ratio();
    let Some(s) = a.content_mut().get_mut::<Leader>() else {
        return;
    };
    let mut next = s.used_steps + 1;
    while f64::from(next) * evade_step < 1. - 1e-9 && hp < 1. - f64::from(next) * evade_step - 1e-9
    {
        next += 1;
    }
    if next > s.used_steps + 1 {
        s.used_steps = next - 1;
        let mut buff = Buff::new(
            "reg:evade",
            json!({"dodgePhys": evade_chance, "dodgeArts": evade_chance}),
        );
        buff.left = *evade_time;
        a.put(buff);
    }
}

#[derive(Debug)]
struct PoisonSource(Payload);

fn poison(b: &mut Battle, source: Payload, target: usize, amount: f64, duration: f64) {
    let ally = b.actor_mut(target);
    if amount <= 0. || duration <= 0. || !ally.alive {
        return;
    }
    ally.content_mut().insert(PoisonSource(source));
    let mut buff = Buff::new("reg:poison", Value::Null);
    buff.left = duration;
    buff.ticker = Some(Cadence::delayed(1.).ticker(amount, |b, target, buff| {
        let Some(source) = b.actors()[target].content().get::<PoisonSource>() else {
            return;
        };
        let Some(ticker) = buff.ticker else { return };
        let mut hit = source.0.hit(b, DamageType::True, ticker.data, DamagePath::NotApplicable, AttackType::Normal);
        hit.can_dodge = false;
        hit.ignore_select = true;
        hit.tags.extend(["enemyAbility", "poison"]);
        b.deal_damage(target, hit);
    }));
    ally.extend_periodic(buff);
}

const ACID: &str = "reg:acid";

#[derive(Clone, Copy, Debug)]
struct RainField {
    side: i32,
    col: i32,
    end: f64,
}

impl RainField {
    // Applies the rain to the units it covers now. The first refresh happens as the cast starts,
    // before its animation ends.
    fn refresh(self, b: &mut Battle, source: usize, rain: Rain) {
        let remaining = self.end - b.time();
        for a in b.actors_mut() {
            // The rain falls on the player's units, trap-or-item summons excepted.
            let covered = a.is_default_ally()
                && a.alive
                && !a.hidden
                && (a.tile().1 - self.col).signum() == self.side;
            let attached = a
                .buffs()
                .iter()
                .any(|v| v.key == ACID && v.source == Some(source));
            if attached && !covered {
                a.remove(ACID);
            } else if covered && !attached {
                // The attack speed change applies at once. Only the damage waits for its first interval.
                let mut buff = Buff::new(ACID, json!({"aspd":rain.aspd}));
                buff.left = remaining;
                buff.source = Some(source);
                buff.ticker = Some(Cadence::delayed(rain.interval).ticker(rain.damage, acid_tick));
                a.put(buff);
            }
        }
    }
}

fn acid_tick(b: &mut Battle, i: usize, buff: &Buff) {
    let (Some(source), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let mut hit = DamageEvent::classified(
        Some(source), DamageType::True, ticker.data,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    hit.can_dodge = false;
    hit.ignore_select = true;
    hit.is_skill = true;
    hit.tags.push("enemyAbility");
    b.deal_damage(i, hit);
}

#[derive(Debug)]
struct Action {
    clip: super::helpers::AttackClip,
    event: f64,
    end: f64,
    kind: ActionKind,
}

#[derive(Debug)]
enum ActionKind {
    Attack(AttackCast, Vec<usize>),
    Net,
    Rain,
}

impl Action {
    fn skill(a: &Actor, kind: ActionKind, frames: f64, event: f64) -> Self {
        let clip = Cast::Clip(frames * CLIP_FRAME);
        Self {
            clip: Default::default(),
            event: clip.at(a, event * CLIP_FRAME),
            end: clip.seconds(a),
            kind,
        }
    }
}

fn shoot(b: &mut Battle, i: usize, attack: AttackCast, targets: Vec<usize>, damage: f64, duration: f64) {
    let bolt = b.payload(i);
    for j in targets {
        if !is_ally(&b.actors()[j]) {
            continue;
        }
        b.enemy_projectile(
            i,
            EnemyShotTarget::Homing(j),
            10.,
            false,
            move |b, target, _, _| {
                let Some(j) = target else { return };
                let hit = attack.bind(bolt.hit(b, DamageType::Phys, bolt.attack(b), DamagePath::Ranged, AttackType::Normal));
                b.deal_damage(j, hit);
                poison(b, bolt, j, damage, duration);
            },
        );
    }
}

fn leader_tick(b: &mut Battle, i: usize, p: &Params) {
    let dt = b.dt();
    let Params::Leader {
        attack_targets,
        attack_batch,
        net_period,
        net_targets,
        net_batch,
        web,
        poison_damage,
        poison_duration,
        rain,
        ..
    } = p
    else {
        return;
    };
    let now = b.time();
    let a = b.actor_mut(i);
    let can_cast = super::helpers::observe_attack_state(a, now);
    let interval = a.free_attack_spacing(a.content().get::<Leader>().map_or(0., |s| s.attack) + dt);
    let rate = a.slow_down();
    let Some(s) = a.content_mut().get_mut::<Leader>() else {
        return;
    };
    let check = s.evade.advance(dt, Cadence::delayed(1.));
    if can_cast {
        s.attack += dt;
    }
    // Skill timers keep running while control effects prevent a cast; each skill's cooldown starts when
    // its cast ends. The main attack's interval restarts as the skill starts.
    let casting = s.action.as_ref().map(|a| &a.kind);
    if !matches!(casting, Some(ActionKind::Net)) {
        s.net -= dt * rate;
    }
    if !matches!(casting, Some(ActionKind::Rain)) {
        s.rain -= dt * rate;
    }
    let mut shots = None;
    let mut web_shot = false;
    if let Some(action) = &mut s.action {
        let (release, done) = action.clip.advance(dt, can_cast, action.event, action.end);
        match &mut action.kind {
            ActionKind::Attack(attack, targets) if release => shots = Some((*attack, std::mem::take(targets))),
            ActionKind::Net => {
                web_shot = release;
                if done {
                    s.net = *net_period;
                }
            }
            ActionKind::Rain if done => {
                if let Some(rain) = rain {
                    s.rain = rain.cooldown;
                }
            }
            _ => {}
        }
        if done {
            s.action = None;
        }
    }
    let attack = can_cast && s.action.is_none() && s.attack + 1e-9 >= interval;
    let net_due = s.net <= 1e-9;
    let rain_due = s.rain <= 1e-9;
    s.rain_field = s.rain_field.filter(|field| now + 1e-9 < field.end);
    let active_field = s.rain_field;
    if check {
        check_evade(a, p);
    }
    if let (Some(field), Some(rain)) = (active_field, *rain) {
        field.refresh(b, i, rain);
    }
    if let Some((attack, targets)) = shots {
        shoot(b, i, attack, targets, *poison_damage, *poison_duration);
    }
    if web_shot {
        shoot_webs(b, i, web, *net_targets, *net_batch);
    }
    if !attack {
        return;
    }
    // Acid rain needs no target and takes the turn before the net.
    // It holds the turn for 55 frames.
    if let Some(rain) = *rain
        && rain_due
        && can_cast_skill(&b.actors()[i], now, "AcidRain")
    {
        let action = Action::skill(&b.actors()[i], ActionKind::Rain, 55., 55.);
        let col = b.actors()[i].tile().1;
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() {
            s.attack = 0.;
            s.action = Some(action);
            let side = if s.rained { 1 } else { -1 };
            s.rained = !s.rained;
            let field = RainField {
                side,
                col,
                end: now + rain.duration,
            };
            s.rain_field = Some(field);
            field.refresh(b, i, rain);
        }
        return;
    }
    // The net needs one candidate to be cast. The actual targets are drawn only at the cast's event,
    // 31 frames into its 63.
    if net_due
        && can_cast_skill(&b.actors()[i], now, "Net")
        && (0..b.actors().len()).any(|j| Selection::Net.accepts(b, i, j))
    {
        let action = Action::skill(&b.actors()[i], ActionKind::Net, 63., 31.);
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() {
            s.attack = 0.;
            s.action = Some(action);
        }
        return;
    }
    let targets = pick_by_hp(b, i, *attack_targets, *attack_batch, Selection::Attack);
    if !targets.is_empty() {
        // The attack locks its targets as the cast starts and strikes at the attack event
        // (frame 17 of 57 at base speed).
        let a = b.actor_mut(i);
        let Some((event, recovery)) = a.attack_swing()
        else {
            b.record_missing_field(i, "acspider.attackTiming");
            return;
        };
        // Scale the event at raw attack speed, but do not let fractional
        // recovery hold the next turn past its whole-frame attack period.
        let recovery = recovery.min((interval - event).max(0.));
        let attack = b.begin_enemy_attack(i, DamageType::Phys);
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() {
            s.attack = 0.;
            s.action = Some(Action {
                clip: Default::default(),
                event,
                end: event + recovery,
                kind: ActionKind::Attack(attack, targets),
            });
        }
    }
}

fn shoot_webs(b: &mut Battle, i: usize, web: &str, targets: usize, batch: usize) {
    let host = b.deployed_ref(i);
    for j in pick_by_hp(b, i, targets, batch, Selection::Net) {
        // The web flies at 10 tiles per second and its effect comes on the hit.
        let web = web.to_owned();
        b.enemy_projectile(
            i,
            EnemyShotTarget::Homing(j),
            10.,
            false,
            move |b, target, _, _| {
                if let (Some(i), Some(j)) = (host.live(b), target) {
                    spawn_web(b, i, &web, j);
                }
            },
        );
    }
}

fn spawn_web(b: &mut Battle, i: usize, web: &str, j: usize) {
    let (x, y) = b.actors()[j].position();
    let parent = b.actors()[i].spawn_input();
    // The web carries the round's health multiplier like any other enemy. The leader's own spawn mods
    // leave it out, because its health comes from the leader pool.
    let mods = b.boss_summon_mods_for(i, 1.);
    let input = json!({
        "enemyKey": web, "countInTotal": false, "ownerPlayerId": b.actor_player_id(i),
        "sourcePlayerId": parent["sourcePlayerId"], "mods": mods,
        "route": {"motion":"WALK", "start":[y,x], "end":[y,x], "checkpoints":[["WAIT", 99999]]}
    });
    let now = b.time();
    if let Some(k) = b.spawn_boss_enemy(input, Some((x, y)))
        && let Some(s) = b.actor_mut(k).content_mut().get_mut::<Web>()
    {
        s.summoned_at = Some(now);
    }
}

fn is_ally(a: &Actor) -> bool {
    a.alive && a.is_default_ally()
}

/// The web prevents blocking, attacks and skills. It ends when a bound operator leaves or moves.
fn web_tick(b: &mut Battle, i: usize, loss: f64) {
    let dt = b.dt();
    let now = b.time();
    let a = b.actor_mut(i);
    let hp_loss = a.effective_max_hp() * loss;
    let Some(s) = a.content_mut().get_mut::<Web>() else {
        return;
    };
    // Projectiles land before enemy ticks. A new web first updates on the following frame.
    if s.summoned_at == Some(now) {
        return;
    }
    if s.elapsed.advance(dt, Cadence::delayed(1.)) {
        b.lose_hp(i, hp_loss, None, &[]);
        if !b.actors()[i].alive {
            return;
        }
    }
    let (x, y) = b.actors()[i].position();
    let bound = b.aura_members(
        i,
        "web",
        |b, j| {
            let a = &b.actors()[j];
            a.is_operator() && a.alive && !a.hidden && a.overlaps_circle(x, y, WEB_RADIUS)
        },
        |b, j| !b.actors()[j].is_target_free(),
    );
    let now_bound = bound.iter().map(|&j| (j, b.actors()[j].deployment())).collect();
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<Web>() else {
        return;
    };
    let before = std::mem::replace(&mut s.bound, now_bound);
    if before.into_iter().any(|(j, seq)| !b.actors()[j].alive || b.actors()[j].deployment() != seq) {
        b.kill_wave_actor(i, None);
        return;
    }
    let key = format!("reg:bind:{}", i + 1);
    let all = 0..b.actors().len();
    b.lease_aura(all, &key, None, Some(i), |_, j| bound.contains(&j), || {
        let mut bind = Buff::new(&key, json!({"blockCnt": -99}));
        bind.source = Some(i);
        bind.flags = json!({"disarm": true, "silence": true});
        bind
    });
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| match a.config::<Params>() {
        Some(Params::Leader {
            net_start, rain, ..
        }) => {
            // The leader is self-bound (自缚), immune to displacement and unblockable.
            let mut bound = Buff::new("reg:selfBound", Value::Null);
            bound.persist = true;
            bound.flags = json!({"selfBound":true,"unblockable":true,"noDisplace":true});
            b.actor_mut(i).put(bound);
            b.actor_mut(i).content_mut().insert(Leader {
                attack: f64::INFINITY,
                action: None,
                evade: Beat::default(),
                used_steps: 0,
                net: *net_start,
                rain: rain.map_or(f64::INFINITY, |rain| rain.initial),
                rained: false,
                rain_field: None,
            });
        }
        Some(Params::Web { taunt, .. }) => {
            let a = b.actor_mut(i);
            let mut web = Buff::new("reg:web", json!({"taunt": taunt}));
            web.persist = true;
            web.flags = json!({"noMove": true, "noDisplace": true});
            a.put(web);
            a.content_mut().insert(Web::default());
        }
        None => {}
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| match a.config::<Params>() {
        Some(p @ Params::Leader { .. }) => leader_tick(b, i, p),
        Some(Params::Web { loss, .. }) => web_tick(b, i, *loss),
        None => {}
    }),
    taken: Some(|b, i, a, _, _| {
        if let Some(p @ Params::Leader { .. }) = a.config::<Params>() {
            check_evade(b.actor_mut(i), p);
        }
    }),
    death: Some(|b, i, a, _| {
        if matches!(
            a.config::<Params>(),
            Some(Params::Leader { rain: Some(_), .. })
        ) {
            for actor in b.actors_mut() {
                if actor
                    .buffs()
                    .iter()
                    .any(|v| v.key == ACID && v.source == Some(i))
                {
                    actor.remove(ACID);
                }
            }
        }
        if matches!(a.config::<Params>(), Some(Params::Web { .. })) {
            let key = format!("reg:bind:{}", i + 1);
            for ally in b.actors_mut().iter_mut().filter(|a| is_ally(a)) {
                ally.remove(&key);
            }
        }
    }),
    ..Hooks::EMPTY
};
