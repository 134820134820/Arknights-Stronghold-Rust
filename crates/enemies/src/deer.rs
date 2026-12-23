use super::helpers::fair_order;
use super::*;
use simcore_engine::engine::BuffTicker;

const DOOM_CLIP: f64 = 80. / 30.;
const DOOM_EVENT: f64 = 2.0;
#[derive(Debug)]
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
    doom: f64,
    turn: usize,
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
    let now = b.time();
    b.after_effect(1., false, move |b| {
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
    buff.ticker = Some(BuffTicker {
        interval: 1.,
        acc: 0.,
        data: scale,
        tick: |b, target, buff| {
            let Some(&Surge(source)) = b.actors()[target].content().get::<Surge>() else {
                b.record_missing_field(target, "content.surge.source");
                return;
            };
            let Some(ticker) = buff.ticker else {
                b.record_missing_field(target, "buff.ticker.data");
                return;
            };
            let mut event = DamageEvent::new(
                Some(source),
                DamageType::Arts,
                b.actors()[source].attack() * ticker.data,
            );
            event.can_dodge = false;
            event.tags.push("enemyAbility");
            b.deal_damage(target, event);
        },
    });
    let a = b.actor_mut(j);
    a.content_mut().insert(Surge(i));
    a.put(buff);
}

fn start_attack(b: &mut Battle, i: usize, n: usize) {
    // Targets are chosen when the shot is released, 30 frames into the 90-frame attack clip at base speed.
    let now = b.time();
    let a = b.actor_mut(i);
    let Some((wind, _)) = a
        .enemy_definition()
        .and_then(|d| d.attack_swing(a.interval(), a.slow_down()))
    else {
        b.record_missing_field(i, "acdeer.attackTiming");
        return;
    };
    a.record_attack(now);
    b.after_effect(wind, false, move |b| {
        if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
            return;
        }
        let Some(state) = b.actors()[i].content().get::<Deer>() else {
            return;
        };
        let mut turn = state.turn;
        let targets = fair_order(b, i, &mut turn);
        if let Some(st) = b.actor_mut(i).content_mut().get_mut::<Deer>() {
            st.turn = turn;
        }
        sweep(b, i, &targets, n);
    });
}

// The sweep advances at 5 tiles/s after release.
fn sweep(b: &mut Battle, i: usize, targets: &[usize], n: usize) {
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
                for target in allies {
                    if b.actors()[target].tile() == (row, col) && b.enemy_area_selectable(i, target)
                    {
                        let mut event =
                            DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack());
                        event.is_attack = true;
                        b.deal_damage(target, event);
                    }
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
            doom: num(&p.doom, "initCooldown", 0.),
            turn: 0,
        });
    }),
    tick_hidden: true,
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    tick: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.deer.params");
            return;
        };
        let now = b.time();
        let a = b.actor_mut(i);
        let ratio = a.effective_hp_ratio();
        let can_cast = super::helpers::observe_attack_state(a, now);
        let silenced = a.flag(Flag::Silence);
        let interval = a.attack_period();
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
        if can_cast {
            st.acc += DT;
        }
        let ready = can_cast && st.acc + 1e-9 >= interval && now >= st.held;
        let may_lasso = !silenced && !p.lasso.is_null() && st.lasso <= 1e-9;
        let may_doom = !p.doom.is_null() && st.doom <= 1e-9;
        let low = st.low;
        let mut turn = st.turn;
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
                let targets = fair_order(b, i, &mut turn);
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
                st.turn = turn;
                if use_lasso {
                    st.held = now;
                    st.lasso = num(&p.lasso, "cooldown", 0.).max(DT);
                    start_lasso(b, i, targets, p, low);
                } else {
                    st.held = now + DOOM_CLIP;
                    st.suicide = Some((now + DOOM_CLIP, num(&p.doom["bb"], "value", 0.).abs()));
                    st.doom = (num(&p.doom, "cooldown", 0.) + DOOM_CLIP).max(DT);
                    let scale = num(&p.doom["bb"], "atk_scale", 0.);
                    // Doom's hit lands DOOM_EVENT seconds into the clip, not as the cast begins,
                    // and is lost if the deer cannot finish the cast.
                    b.after_effect(DOOM_EVENT, false, move |b| {
                        if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
                            return;
                        }
                        let targets: Vec<_> = (0..b.actors().len())
                            .filter(|&j| b.enemy_area_selectable(i, j))
                            .collect();
                        for j in targets {
                            let amount = b.actors()[i].attack() * scale;
                            if amount > 0. {
                                let mut event = DamageEvent::new(Some(i), DamageType::Arts, amount);
                                event.can_dodge = false;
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
        st.lasso -= DT;
        st.doom -= DT;
    }),
    ..Hooks::EMPTY
};
