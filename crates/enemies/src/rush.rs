use super::*;
use simcore_engine::engine::DamageEvent;
#[derive(Clone, Debug)]
pub(super) struct Params {
    listener: Cadence,
    interval: f64,
    limit: u32,
    speed: f64,
    scale: f64,
    damage: DamageType,
}
// The two enemies share charge timing and scaling rules.
// The lancer strikes for physical damage and the stick wielder deals Arts damage.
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
        listener: if mmstck { Cadence::delayed(0.1) } else { Cadence::immediate(0.1) },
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
    listen: Beat,
    elapsed: Beat,
    count: u32,
}
fn held(a: &Actor) -> bool {
    a.has_catalogue_status("stun") || a.has_catalogue_status("bind")
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ab| {
        let a = battle.actor_mut(i);
        let mut rush = Rush::default();
        rush.active = rush.listen.advance(0., ab.config::<Params>().unwrap().listener)
            && a.blocker().is_none() && !held(a);
        a.content_mut().insert(rush);
    }),
    tick_hidden: true,
    tick: Some(|b, i, ab| {
        let dt = b.dt();
        let p = ab.config::<Params>().unwrap();
        let a = b.actor_mut(i);
        let held = held(a);
        let free = a.blocker().is_none();
        let s = a.content_mut().get_or_default::<Rush>();
        let check = s.listen.advance(dt, p.listener);
        if check && held {
            if s.active {
                s.active = false;
                a.remove("ab:rush");
            }
            return;
        }
        if !s.active {
            if check && free {
                s.active = true;
                s.elapsed.reset();
                s.count = 0;
            }
            return;
        }
        if s.count >= p.limit || p.interval <= 0. {
            return;
        }
        let prev = s.count;
        s.count += s.elapsed.advance_many(dt, Cadence::delayed(p.interval), (p.limit - prev) as usize) as u32;
        if prev != s.count {
            let mut buff = Buff::new("ab:rush", json!({"movePct": p.speed * s.count as f64}));
            buff.persist = true;
            a.put(buff);
        }
    }),
    attached: Some(|b, i, j, ab| {
        let a = b.actor_mut(i);
        if !std::mem::take(&mut a.content_mut().get_or_default::<Rush>().active) {
            return;
        }
        let p = ab.config::<Params>().unwrap();
        let (amount, kind) = (a.movement_speed() * p.scale, p.damage);
        a.remove("ab:rush");
        if amount > 0. && b.actors()[j].is_alive() {
            let mut d = DamageEvent::from_value(i, kind, amount, DamagePath::Melee, AttackType::Normal);
            d.no_sp = true;
            d.is_skill = true;
            d.tags = vec!["enemyAbility", "rush"];
            b.deal_damage(j, d);
        }
    }),
    ..Hooks::EMPTY
};
