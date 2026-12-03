use super::*;
use simcore_engine::engine::DamageEvent;
#[derive(Debug)]
pub(super) struct Params {
    interval: f64,
    limit: u32,
    speed: f64,
    scale: f64,
    damage: DamageType,
}
// dlancer reads rush.dlancer_t[trigger].*, firstattack.*; mmstck the same template under
// Rush.enemy_mmstck_t[trigger].*, FirstAttack.* (enemy_mmstck_t_atk deals MAGICAL, dlancer_t_atk PHYSICAL).
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    let mmstck = a.key.starts_with("enemy_1413_mmstck");
    let t = |key: &str| {
        if mmstck {
            key.replace("rush.dlancer_t", "Rush.enemy_mmstck_t")
                .replace("firstattack.", "FirstAttack.")
        } else {
            key.to_owned()
        }
    };
    let interval = a.talent_or(&t("rush.dlancer_t[trigger].interval"), 0.5);
    Params {
        interval: if interval > 0. {
            interval.max(0.05)
        } else {
            interval
        },
        limit: a
            .talent_or(&t("rush.dlancer_t[trigger].trig_cnt"), 0.)
            .clamp(0., 250.)
            .ceil() as u32,
        speed: a.talent_or(&t("rush.dlancer_t[trigger].move_speed"), 0.),
        scale: a.talent_or(&t("firstattack.atk_scale"), 0.),
        damage: if a.record["damage"] == "arts" {
            DamageType::Arts
        } else {
            DamageType::Phys
        },
    }
}
#[derive(Debug, Default)]
struct Rush {
    active: bool,
    listen: f64,
    elapsed: f64,
    count: u32,
}
fn held(a: &Actor) -> bool {
    a.has_catalogue_status("stun") || a.has_catalogue_status("bind")
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let a = battle.actor_mut(i);
        let active = a.blocker().is_none() && !held(a);
        a.content_mut().insert(Rush {
            active,
            ..Default::default()
        });
    }),
    tick_hidden: true,
    tick: Some(|b, i, ab| {
        let p = ab.config::<Params>().unwrap();
        let a = b.actor_mut(i);
        let held = held(a);
        let free = a.blocker().is_none();
        let s = a.content_mut().get_or_default::<Rush>();
        s.listen += DT;
        if s.listen < 0.1 - 1e-9 {
            return;
        }
        s.listen -= 0.1;
        if held {
            if s.active {
                s.active = false;
                a.remove("ab:rush");
            }
            return;
        }
        if !s.active {
            if free {
                s.active = true;
                s.elapsed = 0.;
                s.count = 0;
            }
            return;
        }
        if s.count >= p.limit || p.interval <= 0. {
            return;
        }
        s.elapsed += 0.1;
        let prev = s.count;
        while s.elapsed >= p.interval - 1e-9 && s.count < p.limit {
            s.count += 1;
            s.elapsed -= p.interval;
        }
        if prev != s.count {
            let mut buff = Buff::new("ab:rush", json!({"movePct": p.speed * s.count as f64}));
            buff.persist = true;
            a.put(buff);
        }
    }),
    dealt: Some(|b, i, j, ab, _, _| {
        let a = b.actor_mut(i);
        if !std::mem::take(&mut a.content_mut().get_or_default::<Rush>().active) {
            return;
        }
        let p = ab.config::<Params>().unwrap();
        let (amount, kind) = (a.movement_speed() * p.scale, p.damage);
        a.remove("ab:rush");
        if amount > 0. && b.actors()[j].is_alive() {
            let mut d = DamageEvent::new(Some(i), kind, amount);
            d.can_dodge = false;
            d.no_sp = true;
            d.is_skill = true;
            d.tags = vec!["enemyAbility", "rush"];
            b.deal_damage(j, d);
        }
    }),
    ..Hooks::EMPTY
};
