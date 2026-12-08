use super::*;
use simcore_engine::engine::BuffTicker;
use std::collections::BTreeMap;

const WEB: &str = "enemy_9036_acweb";

#[derive(Debug)]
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
        duration: f64,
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
            duration: talent("Bundling.duration", 25.),
            loss: talent("Bundling.hp_ratio", 0.04),
            taunt: talent("Bundling.taunt_level", 1.),
        };
    }
    let net = input.skill("Net");
    let rain = input.skill("AcidRain");
    let (start, period) = match (num(net, "cooldown", 0.), num(net, "spCost", 0.)) {
        (cd, _) if cd > 0. => (num(net, "initCooldown", 0.), cd.max(DT)),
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
            cooldown: num(rain, "cooldown", 0.).max(DT),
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
    evade: f64,
    used_steps: u32,
    net: f64,
    rain: f64,
    rained: bool,
}

#[derive(Debug, Default)]
struct Web {
    elapsed: f64,
    host: Option<Option<usize>>,
}

fn pick_by_hp(b: &mut Battle, i: usize, limit: usize, batch: usize, random: bool) -> Vec<usize> {
    let mut by_owner = BTreeMap::<String, Vec<usize>>::new();
    for j in 0..b.actors().len() {
        if b.enemy_can_target(i, j, true) {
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
        if random {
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
struct PoisonSource(usize);

fn poison(b: &mut Battle, source: usize, target: usize, amount: f64, duration: f64) {
    let ally = b.actor_mut(target);
    if amount <= 0. || duration <= 0. || !ally.alive {
        return;
    }
    ally.content_mut().insert(PoisonSource(source));
    let mut buff = Buff::new("reg:poison", Value::Null);
    buff.left = duration;
    buff.ticker = Some(BuffTicker {
        interval: 1.,
        acc: 0.,
        data: amount,
        tick: |b, target, buff| {
            let Some(source) = b.actors()[target].content().get::<PoisonSource>() else {
                return;
            };
            let Some(ticker) = buff.ticker else { return };
            let mut hit = DamageEvent::new(Some(source.0), DamageType::True, ticker.data);
            hit.can_dodge = false;
            hit.ignore_select = true;
            hit.tags.extend(["enemyAbility", "poison"]);
            b.deal_damage(target, hit);
        },
    });
    ally.put(buff);
}

fn acid_rain(b: &mut Battle, source: usize, rain: Rain, side: i32) {
    let col = b.actors()[source].tile().1;
    let end = b.time() + rain.duration;
    b.every_effect(rain.interval, false, move |b| {
        if !b.actors()[source].alive || b.time() > end + 1e-9 {
            return false;
        }
        for enemy_side in [false, true] {
            for i in 0..b.actors().len() {
                let actor = &b.actors()[i];
                if i == source
                    || actor.is_enemy() != enemy_side
                    || actor.is_device()
                    || !actor.alive
                    || actor.hidden
                    || (actor.tile().1 - col).signum() != side
                {
                    continue;
                }
                let mut buff = Buff::new("reg:acid", json!({"aspd":rain.aspd}));
                buff.left = rain.interval + 0.15;
                b.actor_mut(i).put(buff);
                if enemy_side {
                    b.lose_hp(i, rain.damage, None, &[]);
                } else {
                    let mut hit = DamageEvent::new(Some(source), DamageType::True, rain.damage);
                    hit.can_dodge = false;
                    hit.ignore_select = true;
                    hit.is_skill = true;
                    hit.tags.push("enemyAbility");
                    b.deal_damage(i, hit);
                }
            }
        }
        b.time() + rain.interval <= end + 1e-9
    });
}

fn leader_tick(b: &mut Battle, i: usize, p: &Params) {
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
    let can_cast = a.can_cast_enemy_skill(now, false);
    let interval = a.interval();
    let Some(s) = a.content_mut().get_mut::<Leader>() else {
        return;
    };
    s.evade += DT;
    let check = s.evade + 1e-9 >= 1.;
    if check {
        s.evade -= 1.;
    }
    if can_cast {
        s.attack += DT;
    }
    let attack = can_cast && s.attack >= interval;
    if check {
        check_evade(a, p);
    }
    if attack {
        let targets = pick_by_hp(b, i, *attack_targets, *attack_batch, false);
        if !targets.is_empty() {
            if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() {
                s.attack = 0.;
            }
            for j in targets {
                let mut hit = DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack());
                hit.is_attack = true;
                b.deal_damage(j, hit);
                poison(b, i, j, *poison_damage, *poison_duration);
            }
            b.actor_mut(i).record_attack(now);
        }
    }
    let can_cast = b.actors()[i].can_cast_enemy_skill(now, false);
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() else {
        return;
    };
    s.net -= DT;
    if s.net <= 1e-9 && can_cast {
        s.net = *net_period;
        spawn_webs(b, i, web, *net_targets, *net_batch);
    }
    if let Some(rain) = *rain {
        let can_cast = b.actors()[i].can_cast_enemy_skill(now, false);
        let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() else {
            return;
        };
        s.rain -= DT;
        if s.rain <= 1e-9 && can_cast {
            s.rain = rain.cooldown;
            let side = if s.rained { 1 } else { -1 };
            s.rained = !s.rained;
            acid_rain(b, i, rain, side);
        }
    }
}

fn spawn_webs(b: &mut Battle, i: usize, web: &str, targets: usize, batch: usize) {
    for j in pick_by_hp(b, i, targets, batch, true) {
        let host = &b.actors()[j];
        let (x, y) = host.position();
        let parent = b.actors()[i].spawn_input();
        // Summoned webs inherit the round's full enemy scale (only the leader uses the boss HP pool).
        let mods = b.boss_summon_mods_for(i, 1.);
        let input = json!({
            "enemyKey": web, "countInTotal": false, "ownerPlayerId": b.actor_player_id(i),
            "sourcePlayerId": parent["sourcePlayerId"], "mods": mods,
            "route": {"motion":"WALK", "start":[y,x], "end":[y,x], "checkpoints":[["WAIT", 99999]]}
        });
        if let Some(k) = b.spawn_boss_enemy(input, Some((x, y)))
            && let Some(s) = b.actor_mut(k).content_mut().get_mut::<Web>()
        {
            s.host = Some(Some(j));
        }
    }
}

fn is_ally(a: &Actor) -> bool {
    a.alive && !a.is_enemy() && !a.device
}

fn web_tick(b: &mut Battle, i: usize, duration: f64, loss: f64) {
    let a = b.actor_mut(i);
    let hp_loss = a.effective_max_hp() * loss;
    let Some(s) = a.content_mut().get_mut::<Web>() else {
        return;
    };
    s.elapsed += DT;
    let host = s.host;
    if s.elapsed + 1e-9 >= 1. {
        s.elapsed -= 1.;
        b.lose_hp(i, hp_loss, None, &[]);
        if !b.actors()[i].alive {
            return;
        }
    }
    let host = match host {
        Some(host) => host,
        None => {
            let (x, y) = b.actors()[i].position();
            let host = b
                .actors()
                .iter()
                .position(|a| is_ally(a) && (a.x - x).abs() < 0.5 && (a.y - y).abs() < 0.5);
            if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Web>() {
                s.host = Some(host);
            }
            host
        }
    };
    let Some(j) = host else { return };
    if !is_ally(&b.actors()[j]) {
        b.kill_wave_actor(i, None);
        return;
    }
    let mut bind = Buff::new(&format!("reg:bind:{}", i + 1), json!({"blockCnt": -99}));
    bind.left = duration;
    bind.flags = json!({"disarm": true, "silence": true});
    b.actor_mut(j).put(bind);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| match a.config::<Params>() {
        Some(Params::Leader {
            net_start, rain, ..
        }) => {
            b.actor_mut(i).content_mut().insert(Leader {
                attack: f64::INFINITY,
                evade: 0.,
                used_steps: 0,
                net: *net_start,
                rain: rain.map_or(f64::INFINITY, |rain| rain.initial),
                rained: false,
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
        Some(Params::Web { duration, loss, .. }) => web_tick(b, i, *duration, *loss),
        None => {}
    }),
    taken: Some(|b, i, a, _, _| {
        if let Some(p @ Params::Leader { .. }) = a.config::<Params>() {
            check_evade(b.actor_mut(i), p);
        }
    }),
    death: Some(|b, i, a, _| {
        if matches!(a.config::<Params>(), Some(Params::Web { .. })) {
            let key = format!("reg:bind:{}", i + 1);
            for ally in b.actors_mut().iter_mut().filter(|a| is_ally(a)) {
                ally.remove(&key);
            }
        }
    }),
    ..Hooks::EMPTY
};
