use super::*;
use simcore_engine::engine::EnemyShotTarget;
#[derive(Debug, Default)]
struct Bomb {
    pending: Option<u32>,
    landed: bool,
    waited: bool,
}
pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("boomb").clone()
}
const RELEASE: f64 = 8. / 30.;
const POST: f64 = 0.667;
fn interrupt(b: &mut Battle, i: usize, cd: f64) {
    let now = b.time();
    let e = b.actor_mut(i);
    e.content_mut().get_or_default::<Bomb>().pending = None;
    e.content_mut().insert(SkillCooldown(cd.max(DT)));
    e.pause_until(now);
}
fn finish(b: &mut Battle, i: usize, speed: f64, landed: bool) {
    let now = b.time();
    let e = b.actor_mut(i);
    if !e.alive {
        return;
    }
    let bomb = e.content_mut().get_or_default::<Bomb>();
    if landed {
        bomb.landed = true;
    } else {
        bomb.waited = true;
    }
    if bomb.landed && bomb.waited {
        e.pause_until(now);
        if speed > 0. {
            let mut buff = Buff::new("ab:bombRun", json!({"moveMul":speed}));
            buff.persist = true;
            e.put(buff);
        }
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let sk = a.config::<Value>().unwrap();
        if sk.is_null() {
            return;
        }
        let cd = num(sk, "cooldown", 0.);
        let now = b.time();
        let e = &b.actors()[i];
        if e.flag(Flag::Stun)
            && e.content()
                .get::<Bomb>()
                .is_some_and(|s| s.pending.is_some())
        {
            interrupt(b, i, cd);
        }
        let e = b.actor_mut(i);
        if !tick_cooldown(e, num(sk, "initCooldown", 0.)) || !e.can_cast_enemy_skill(now, false) {
            return;
        }
        let r = e.enemy_definition().unwrap().range_radius;
        let Some(t) = b
            .enemy_skill_targets(i, if r == 0. { 2. } else { r })
            .first()
            .copied()
        else {
            return;
        };
        let speed = num(&sk["bb"], "move_speed", 0.);
        let cast_tick = b.tick;
        let e = b.actor_mut(i);
        e.content_mut().insert(SkillCooldown(f64::INFINITY));
        e.content_mut().insert(Bomb {
            pending: Some(cast_tick),
            ..Default::default()
        });
        e.extend_pause(now + RELEASE + 10. + POST);
        b.after_effect(RELEASE, false, move |b| {
            let e = &b.actors()[i];
            if !e.alive
                || !e
                    .content()
                    .get::<Bomb>()
                    .is_some_and(|s| s.pending == Some(cast_tick))
            {
                return;
            }
            if e.flag(Flag::Stun) {
                interrupt(b, i, cd);
                return;
            }
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Bomb>()
                .pending = None;
            let atk = b.actors()[i].attack();
            b.enemy_projectile(
                i,
                EnemyShotTarget::Homing(t),
                5.,
                true,
                move |b, hit, x, y| {
                    let (r, c) = hit
                        .map_or(((y + 0.5).floor() as i32, (x + 0.5).floor() as i32), |t| {
                            b.actors()[t].tile()
                        });
                    if let Some(j) = hit {
                        helpers::hurt(b, Some(i), j, atk, DamageType::Phys);
                    }
                    for j in 0..b.actors().len() {
                        let (y, x) = b.actors()[j].tile();
                        if Some(j) != hit
                            && (y - r).abs().max((x - c).abs()) <= 1
                            && b.enemy_area_selectable(i, j)
                        {
                            helpers::enemy_hit(b, Some(i), j, atk, DamageType::Phys, &["splash"]);
                        }
                    }
                    finish(b, i, speed, true);
                },
            );
            b.after_effect(POST, false, move |b| finish(b, i, speed, false));
        });
    }),
    ..Hooks::EMPTY
};
