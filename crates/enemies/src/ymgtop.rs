use super::*;
#[derive(Debug)]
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
        radius: input.talent_or("RotateDamage.attack@range_radius", 1.),
        scale: input.talent_or("RotateDamage.attack@atk_scale", 1.),
    }
}
#[derive(Debug, Default)]
struct Spin {
    until: f64,
    elapsed: f64,
    suppress: bool,
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    attack_profile: Some(|e, _| EnemyAttackProfile {
        suppress: e.content().get::<Spin>().is_some_and(|s| s.suppress),
        ..Default::default()
    }),
    tick: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        let now = b.time();
        let e = b.actor_mut(i);
        let ready = tick_cooldown(e, p.initial) && e.can_cast_enemy_skill(now, true);
        let pulse = !e.flag(Flag::Silence);
        let can_hit = !(e.flag(Flag::Stun) || e.flag(Flag::Sleep) || e.flag(Flag::Disarm));
        let spin = e.content_mut().get_or_default::<Spin>();
        let mut count = 0;
        if pulse {
            if p.interval > 0. {
                spin.elapsed += DT;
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
                        && b.actors()[j].body_near(x, y, p.radius)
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
        if ready && e.is_alive() {
            e.content_mut().insert(SkillCooldown(p.cd.max(DT)));
            e.content_mut().get_or_default::<Spin>().until = now + p.duration;
        }
        let moved = displaced(e).is_some();
        let spin = e.content_mut().get_or_default::<Spin>();
        spin.suppress = spin.until > now;
        if moved && spin.suppress {
            spin.until = 0.;
        }
    }),
    ..Hooks::EMPTY
};
