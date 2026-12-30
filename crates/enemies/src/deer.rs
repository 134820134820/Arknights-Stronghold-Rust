use super::helpers::most_hated;
use super::*;

const DOOM_CLIP: f64 = 80. / 30.;
const DOOM_EVENT: f64 = 2.0;
/// The lasso is a channelled cast: the lassos leave at its clip's event, the deer stands channelling while one of them
/// holds, and a closing clip ends the cast.
const LASSO_EVENT: f64 = 1.;
const LASSO_END: f64 = 20. / 30.;
#[derive(Clone, Debug)]
pub(super) struct Params {
    lasso: Value,
    doom: Value,
    resist: f64,
    attacks: usize,
    targets: usize,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        lasso: input.skill("Lasso").clone(),
        doom: input.skill("Doom").clone(),
        resist: input.talent_or("Madness.damage_resistance", 0.),
        attacks: input.talent_or("Madness.enemy_smdeer_mad[attack].max_cnt", 1.) as usize,
        targets: input.talent_or("Madness.enemy_smdeer_mad[skill].max_target", 1.) as usize,
    }
}
#[derive(Debug)]
struct Deer {
    suicide: Option<(f64, f64)>,
    low: bool,
    acc: f64,
    held: f64,
    lasso: f64,
    channel: Option<Channel>,
    doom: f64,
}
/// A lasso cast in progress: the operators it holds, when they are caught and when it lets go of them.
#[derive(Debug)]
struct Channel {
    targets: Vec<usize>,
    caught: f64,
    until: f64,
}
#[derive(Debug)]
struct Surge(usize);

fn start_lasso(b: &mut Battle, i: usize, mut targets: Vec<usize>, p: &Params, low: bool) {
    let bb = &p.lasso["bb"];
    let n = if low {
        p.targets
    } else {
        num(bb, "max_target", 1.) as usize
    };
    let duration = num(bb, "projectile_life_time", 0.);
    let scale = num(bb, "atk_scale", 0.);
    // Targets lock at cast start, but the lasso reaches them only one second in.
    targets.truncate(n);
    let (now, event) = (b.time(), event_delay(b.frame(), LASSO_EVENT, 1.));
    if let Some(st) = b.actor_mut(i).content_mut().get_mut::<Deer>() {
        st.channel = Some(Channel {
            targets: targets.clone(),
            caught: now + event,
            until: now + event + duration,
        });
    }
    b.after_effect(event, false, move |b| {
        if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
            return;
        }
        for j in targets {
            if !b.actors()[j].is_alive() || b.actors()[j].is_hidden() {
                continue;
            }
            attach_lasso(b, i, j, duration, scale);
        }
    });
}

fn attach_lasso(b: &mut Battle, i: usize, j: usize, duration: f64, scale: f64) {
    b.status(i, j, Status::Stun, duration);
    let mut buff = Buff::new("boss:surge", Value::Null);
    buff.left = duration;
    buff.ticker = Some(Cadence::delayed(1.).ticker(scale, |b, target, buff| {
        let Some(&Surge(source)) = b.actors()[target].content().get::<Surge>() else {
            b.record_missing_field(target, "content.surge.source");
            return;
        };
        let Some(ticker) = buff.ticker else {
            b.record_missing_field(target, "buff.ticker.data");
            return;
        };
        let mut event = DamageEvent::classified(
            Some(source),
            DamageType::Arts,
            b.actors()[source].attack() * ticker.data,
            DamagePath::Ranged,
            AttackType::Buff,
        );
        event.tags.push("enemyAbility");
        b.deal_damage(target, event);
    }));
    let a = b.actor_mut(j);
    a.content_mut().insert(Surge(i));
    a.put(buff);
    super::helpers::projectile_hit(b, i, j, b.actors()[i].attack() * scale, DamageType::Arts);
}

fn start_attack(b: &mut Battle, i: usize, n: usize) {
    // Targets are chosen when the shot is released, 30 frames into the 90-frame attack clip at base speed.
    let now = b.time();
    let a = b.actor_mut(i);
    let Some((wind, _)) = a.attack_swing()
    else {
        b.record_missing_field(i, "acdeer.attackTiming");
        return;
    };
    let attack = b.begin_enemy_attack(i, DamageType::Phys);
    b.after_effect(wind, false, move |b| {
        if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
            return;
        }
        let targets = most_hated(b, i);
        sweep(b, i, &targets, n, attack);
    });
}

fn sweep(b: &mut Battle, i: usize, targets: &[usize], n: usize, attack: AttackCast) {
    let mut cols = Vec::new();
    for &target in targets {
        let col = b.actors()[target].tile().1;
        if !cols.contains(&col) {
            cols.push(col);
        }
        if cols.len() >= n {
            break;
        }
    }
    let [first, last, ..] = b.battlefield().rect;
    for col in cols {
        for (k, row) in (first..=last).rev().enumerate() {
            b.after_effect(k as f64 * 0.2, false, move |b| {
                if !b.actors()[i].is_alive() {
                    return;
                }
                let allies: Vec<_> = b
                    .actors()
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.is_alive() && !a.is_enemy() && !a.is_device())
                    .map(|(j, _)| j)
                    .collect();
                let struck = allies.into_iter().find(|&target| {
                    b.actors()[target].tile() == (row, col) && b.enemy_area_selectable(i, target)
                });
                if let Some(target) = struck {
                    let event = attack.damage(
                        DamageType::Phys, b.actors()[i].attack(),
                            DamagePath::Ranged,
                            AttackType::Normal,
                        );
                    b.deal_damage(target, event);
                }
            });
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.deer.params");
            return;
        };
        install_status_rejection(b, i, 0, |a, status| {
            status == Status::Stun && a.content().get::<Deer>().is_some_and(|s| s.suicide.is_some())
        });
        let a = b.actor_mut(i);
        super::helpers::bound_leader(a);
        a.content_mut().insert(Deer {
            suicide: None,
            low: false,
            acc: f64::INFINITY,
            held: 0.,
            lasso: num(&p.lasso, "initCooldown", 0.),
            channel: None,
            doom: num(&p.doom, "initCooldown", 0.),
        });
    }),
    tick_hidden: true,
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    tick: Some(|b, i, ability| {
        let dt = b.dt();
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.deer.params");
            return;
        };
        let now = b.time();
        let held_any = b.actors()[i].content().get::<Deer>().and_then(|st| st.channel.as_ref()).is_some_and(|c| {
            now < c.until - 1e-9
                && (now < c.caught - 1e-9
                    || c.targets.iter().any(|&j| b.actors()[j].is_alive() && !b.actors()[j].is_hidden()))
        });
        let a = b.actor_mut(i);
        let ratio = a.effective_hp_ratio();
        let can_cast = super::helpers::observe_attack_state(a, now);
        let silenced = a.flag(Flag::Silence);
        let interval = a.free_attack_spacing(a.content().get::<Deer>().map_or(0., |s| s.acc) + dt);
        let Some(st) = a.content_mut().get_mut::<Deer>() else {
            b.record_missing_field(i, "content.deer");
            return;
        };
        // When the cast ends, normally or interrupted, the boss dies.
        if st.suicide.is_some_and(|(end, _)| !can_cast || now + 1e-9 >= end) {
            let (_, amount) = st.suicide.take().unwrap();
            b.lose_boss_life(amount);
            b.kill_wave_actor(i, None);
            return;
        }
        let entering = !st.low && ratio <= 0.5 + 1e-9;
        st.low |= entering;
        // The skill's cooldown starts as its cast ends, cut short or not.
        if st.channel.is_some() && !(can_cast && held_any) {
            st.channel = None;
            st.held = if can_cast { now + LASSO_END } else { now };
            st.lasso = num(&p.lasso, "cooldown", 0.).max(CLIP_FRAME) + st.held - now;
        }
        if can_cast {
            st.acc += dt;
        }
        let ready = can_cast && st.acc + 1e-9 >= interval && now >= st.held && st.channel.is_none();
        let may_lasso = !silenced && !p.lasso.is_null() && st.lasso <= 1e-9;
        let may_doom = !p.doom.is_null() && st.doom <= 1e-9;
        let low = st.low;
        if entering {
            let mut buff = Buff::new(
                "boss:madness",
                json!({"physTakenMul":1.-p.resist,"artsTakenMul":1.-p.resist}),
            );
            buff.persist = true;
            a.put(buff);
        }
        if ready && (0..b.actors().len()).any(|j| b.enemy_can_target(i, j, true)) {
            if may_lasso || may_doom {
                let targets = most_hated(b, i);
                let use_lasso = may_lasso
                    && (!may_doom
                        || match num(&p.lasso, "priority", 0.)
                            .total_cmp(&num(&p.doom, "priority", 0.))
                        {
                            std::cmp::Ordering::Equal => b.rng_draw() < 0.5,
                            order => order.is_gt(),
                        });
                let Some(st) = b.actor_mut(i).content_mut().get_mut::<Deer>() else {
                    b.record_missing_field(i, "content.deer");
                    return;
                };
                st.acc = 0.;
                if use_lasso {
                    start_lasso(b, i, targets, p, low);
                } else {
                    st.held = now + DOOM_CLIP;
                    st.suicide = Some((now + DOOM_CLIP, num(&p.doom["bb"], "value", 0.).abs()));
                    st.doom = (num(&p.doom, "cooldown", 0.) + DOOM_CLIP).max(CLIP_FRAME);
                    let scale = num(&p.doom["bb"], "atk_scale", 0.);
                    // Doom's hit lands DOOM_EVENT seconds into the clip and is lost if the deer cannot finish the cast.
                    b.after_effect(event_delay(b.frame(), DOOM_EVENT, 1.), false, move |b| {
                        if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
                            return;
                        }
                        let targets: Vec<_> = (0..b.actors().len())
                            .filter(|&j| b.enemy_area_selectable(i, j))
                            .collect();
                        for j in targets {
                            let amount = b.actors()[i].attack() * scale;
                            if amount > 0. {
                                let mut event = DamageEvent::classified(
                                    Some(i), DamageType::Arts, amount,
                                    DamagePath::Melee,
                                    AttackType::Normal,
                                );
                                event.is_skill = true;
                                event.tags.push("enemyAbility");
                                b.deal_damage(j, event);
                            }
                        }
                    });
                }
            } else {
                if let Some(st) = b.actor_mut(i).content_mut().get_mut::<Deer>() {
                    st.acc = 0.;
                }
                start_attack(b, i, if low { p.attacks } else { 1 });
            }
        }
        let Some(st) = b.actor_mut(i).content_mut().get_mut::<Deer>() else {
            b.record_missing_field(i, "content.deer");
            return;
        };
        if st.channel.is_none() {
            st.lasso -= dt;
        }
        st.doom -= dt;
    }),
    ..Hooks::EMPTY
};
