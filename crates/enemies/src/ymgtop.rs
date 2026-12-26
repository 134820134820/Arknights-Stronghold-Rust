// A top that alternates between its normal mode and a spin that damages everything around it.
use super::*;
#[derive(Clone, Debug)]
pub(super) struct Params {
    cd: f64,
    initial: f64,
    duration: f64,
    interval: f64,
    radius: f64,
    scale: f64,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let sk = input.skill("SwitchModeTrigger");
    Params {
        cd: num(sk, "cooldown", if sk.is_null() { 60. } else { 0. }),
        initial: num(sk, "initCooldown", if sk.is_null() { 10. } else { 0. }),
        duration: input.talent_or("EndRotate.rotate_duration", 0.),
        interval: input.talent_or("RotateDamage.interval", 1.),
        // A 1-tile circle by default.
        radius: input.talent_or("RotateDamage.attack@ability_range_radius", 1.),
        // The spin takes its radius from the attack's key and its damage scale from the talent's own `atk_scale`.
        scale: input.talent_or("RotateDamage.atk_scale", 1.),
    }
}
/// Clips played when the spin begins and ends. The top cannot attack during either.
const BEGIN: &str = "spin_begin";
const BEGIN_CLIP: f64 = 14. / 30.;
const END: &str = "spin_end";
const END_CLIP: f64 = 0.5;

#[derive(Debug, Default)]
struct Spin {
    until: f64,
    elapsed: f64,
    suppress: bool,
    m1: bool,
}

/// Plays the clip of the mode just entered, interrupting the current action. A stunned top changes mode
/// without the cast.
fn mode_anim(e: &mut Actor, now: f64, key: &'static str, clip: f64) {
    if !e.can_cast_enemy_skill(now, false) {
        return;
    }
    interrupt_casts(e);
    let cast = Cast::Clip(clip);
    begin_skill(e, key, 0., cast.seconds(e));
    let mut disarm = Buff::new("ab:ymgtopModeAnim", Value::Null);
    disarm.flags = json!({"disarm": true});
    hold_during_cast(e, key, disarm);
}
/// Starts the spin in place of the main attack, on a frame that attack is ready. The switch counts as
/// instant. The spin's damage starts one `RotateDamage.interval` later.
fn switch_mode(b: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let now = b.time();
    let e = b.actor_mut(i);
    let spinning = e.content().get::<Spin>().is_some_and(|s| s.until > now);
    if spinning
        || !skill_turn::ready(e, "SwitchModeTrigger", p.initial)
        || !can_cast_skill(e, now, "SwitchModeTrigger")
    {
        return None;
    }
    begin_skill(e, "SwitchModeTrigger", p.cd, 0.);
    let spin = e.content_mut().get_or_default::<Spin>();
    spin.until = now + p.duration;
    spin.elapsed = 0.;
    spin.m1 = true;
    spin.suppress = true;
    e.switch_enemy_mode(1);
    // Begun in the attack turn: this frame's tick takes its step from it too.
    mode_anim(e, now, BEGIN, BEGIN_CLIP + e.dt());
    Some(0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_turn: Some(|b, i, a, _| switch_mode(b, i, a.config::<Params>().unwrap())),
    tick_hidden: true,
    attack_profile: Some(|e, _| EnemyAttackProfile {
        suppress: e.content().get::<Spin>().is_some_and(|s| s.suppress),
        ..Default::default()
    }),
    tick: Some(|b, i, a| {
        let dt = b.dt();
        let p = a.config::<Params>().unwrap();
        let now = b.time();
        let e = b.actor_mut(i);
        tick_skill(e, BEGIN, 0.);
        tick_skill(e, END, 0.);
        // The spin's cooldown stands still while spinning; the next 60 s start only once the top is back in
        // normal mode.
        let spinning = e.content().get::<Spin>().is_some_and(|s| s.until > now);
        tick_mode_skill(e, "SwitchModeTrigger", p.initial, !spinning, true);
        let pulse = !e.flag(Flag::Silence);
        let can_hit = !(e.flag(Flag::Stun) || e.flag(Flag::Sleep) || e.flag(Flag::Disarm));
        let spin = e.content_mut().get_or_default::<Spin>();
        let mut count = 0;
        // the spin begun this frame, in the attack turn, has its first interval still to run
        let begun_now = spin.m1 && (spin.until - p.duration - now).abs() < 1e-9;
        if pulse && !begun_now {
            if p.interval > 0. {
                spin.elapsed += dt;
                while spin.elapsed >= p.interval - 1e-9 && count < 4 {
                    count += 1;
                    spin.elapsed -= p.interval;
                }
            } else {
                count = 1;
            }
        }
        if spin.until > now && can_hit && count > 0 {
            let (x, y) = b.actors()[i].position();
            let area: Vec<_> = (0..b.actors().len())
                .filter(|&j| {
                    b.enemy_area_selectable(i, j)
                        && !b.actors()[j].is_flying()
                        && b.actors()[j].overlaps_circle(x, y, p.radius)
                })
                .collect();
            for _ in 0..count {
                for &j in &area {
                    let mut hit = DamageEvent::new(
                        Some(i),
                        DamageType::Phys,
                        b.actors()[i].attack() * p.scale,
                    );
                    hit.is_skill = true;
                    hit.can_dodge = false;
                    hit.tags.push("enemyAbility");
                    b.deal_damage(j, hit);
                }
            }
        }
        let e = b.actor_mut(i);
        let moved = displaced(e).is_some();
        let spin = e.content_mut().get_or_default::<Spin>();
        spin.suppress = spin.until > now;
        if moved && spin.suppress {
            spin.until = 0.;
        }
        // The spin ends after its duration or when the top is displaced.
        if spin.m1 && spin.until <= now {
            spin.m1 = false;
            if e.is_alive() {
                super::skill_slots::switch_mode(e, 0);
                mode_anim(e, now, END, END_CLIP);
            }
        }
    }),
    ..Hooks::EMPTY
};
