use super::*;
use simcore_engine::engine::EnemyShotTarget;
/// Whether the bomber has cast its one bomb and whether it has started running since.
#[derive(Debug, Default)]
struct Bomb {
    cast: bool,
    running: bool,
}
pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("boomb").clone()
}
/// The 1 s clip speeds up with attack speed but never slows below normal; the bomb leaves at 0.267 s.
/// The cast does not wait for the bomb to land.
const CAST: Cast = Cast::AttackSpeed { clip: 1., max_scale: Some(1.) };
const RELEASE: f64 = 8. / 30.;
const FALL: f64 = 0.3;

/// As soon as the bomb's cast ends, finished or interrupted, the bomber's movement speed is multiplied by
/// `move_speed` for the rest of the battle.
fn run_after_cast(b: &mut Battle, i: usize, speed: f64) {
    let e = b.actor_mut(i);
    let casting = skill_casting(e, "boomb");
    let bomb = e.content_mut().get_or_default::<Bomb>();
    if !bomb.cast || bomb.running || casting {
        return;
    }
    bomb.running = true;
    if speed > 0. {
        let mut buff = Buff::new("ab:bombRun", json!({"moveMul":speed}));
        buff.persist = true;
        e.put(buff);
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
        tick_skill(b.actor_mut(i), "boomb", num(sk, "initCooldown", 0.));
        run_after_cast(b, i, num(&sk["bb"], "move_speed", 0.));
    }),
    // The bomb picks its own target. The bomber has no ordinary attack.
    attack_turn: Some(|b, i, a, _| {
        let sk = a.config::<Value>().unwrap();
        let e = &b.actors()[i];
        if sk.is_null()
            || !skill_turn::ready(e, "boomb", num(sk, "initCooldown", 0.))
            || e.content().get::<Bomb>().is_some_and(|bomb| bomb.cast)
            || !can_cast_skill(e, b.time(), "boomb")
        {
            return None;
        }
        let r = e.enemy_definition().unwrap().range_radius;
        let t = b.enemy_skill_targets(i, if r == 0. { 2. } else { r }).first().copied()?;
        let e = b.actor_mut(i);
        // One bomb per battle: the cast counts as it starts, interrupted or not.
        let seconds = CAST.seconds(e);
        begin_skill(e, "boomb", f64::INFINITY, seconds);
        e.content_mut().get_or_default::<Bomb>().cast = true;
        let release = CAST.at(e, RELEASE);
        on_skill_event(b, i, "boomb", release, move |b| {
            let shot = b.payload(i);
            let from = b.actors()[i].position();
            let lock = b.deployed_ref(t);
            let (x, y) = b.actors()[t].position();
            b.after_effect(FALL, false, move |b| {
                b.enemy_projectile_from(
                    i,
                    from,
                    lock.live(b).map_or(EnemyShotTarget::Point(x, y), EnemyShotTarget::Homing),
                    5.,
                    true,
                    move |b, hit, x, y| {
                        let (r, c) = hit
                            .map_or(((y + 0.5).floor() as i32, (x + 0.5).floor() as i32), |t| {
                                b.actors()[t].tile()
                            });
                        if let Some(j) = hit {
                            helpers::missile(b, shot, j, 1., DamageType::Phys);
                        }
                        for j in 0..b.actors().len() {
                            let (y, x) = b.actors()[j].tile();
                            if Some(j) != hit
                                && (y - r).abs().max((x - c).abs()) <= 1
                                && shot.source(b).map_or_else(|| b.actors()[j].is_ally_aura_target(), |s| b.enemy_area_selectable(s, j))
                            {
                                helpers::bomb(b, shot, j, 1., "splash");
                            }
                        }
                    },
                );
            });
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
