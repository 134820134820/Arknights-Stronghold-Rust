use super::*;

/// ForeverEnhance is a 1 s cast that adds its stack 0.333333 s in. The swordsman cannot attack during the cast.
const CLIP: f64 = 1.0;
const ENHANCE: f64 = 10. / 30.;
const SKILL: &str = "ForeverEnhance";

/// How many times it can cast ForeverEnhance: it starts with full SP, each cast costs 1 and none is recovered.
pub(super) fn max_sp(enemy: &str) -> u32 {
    match enemy {
        "enemy_10087_hlchgr" => 5,
        "enemy_10087_hlchgr_2" => 7,
        _ => panic!("{enemy} does not cast ForeverEnhance"),
    }
}

#[derive(Clone, Debug)]
pub(super) struct Params {
    interval: f64,
    speed: f64,
    atk: f64,
    casts: u32,
}

pub(super) fn read(a: AbilityInput<'_>) -> Params {
    let bb = &a.skill(SKILL)["bb"];
    Params {
        interval: a.talent("SkillTrigger.interval").expect("enemy_10087_hlchgr has no skill interval"),
        speed: num(bb, "move_speed_add", 0.),
        atk: num(bb, "atk_add", 0.),
        casts: max_sp(a.key),
    }
}

#[derive(Debug, Default)]
struct Charge {
    elapsed: f64,
    spent: u32,
}

/// One more stack: ATK goes up by a share of the base, move speed is multiplied by 1 + 0.2n.
fn enhance(e: &mut Actor, speed: f64, atk: f64) {
    let stacks = e.buffs().iter().find(|v| v.key == "ab:enhance").map_or(0, |f| f.stacks) + 1;
    let mut f = Buff::new("ab:enhance", json!({"atkPct": atk}));
    f.persist = true;
    f.stacks = stacks;
    e.put(f);
    let mut s = Buff::new("ab:enhanceSpeed", json!({"moveMul": 1. + speed * stacks as f64}));
    s.persist = true;
    e.put(s);
}

/// Every `interval` seconds from birth, while below `max_stack_cnt` stacks and with SP left, it casts
/// ForeverEnhance, interrupting its current ability. Silence does not prevent it, but it cannot cast while
/// stunned, frozen, asleep, levitated or pushed. A failed attempt costs nothing and waits for the next interval.
/// The SP runs out before the stacks reach their cap (10 or 15).
fn tick(b: &mut Battle, i: usize, p: &Params) {
    let dt = b.dt();
    let now = b.time();
    let e = b.actor_mut(i);
    tick_skill(e, SKILL, 0.);
    let c = e.content_mut().get_or_default::<Charge>();
    c.elapsed += dt;
    if c.elapsed < p.interval - 1e-9 {
        return;
    }
    c.elapsed -= p.interval;
    let spent = c.spent;
    if spent >= p.casts || !e.can_cast_enemy_skill(now, false) || !skill_ready(e, SKILL) {
        return;
    }
    e.content_mut().get_or_default::<Charge>().spent += 1;
    interrupt_casts(e);
    let cast = Cast::Clip(CLIP);
    begin_skill(e, SKILL, 0., cast.seconds(e));
    let mut disarm = Buff::new("ab:enhanceCast", Value::Null);
    disarm.flags = json!({"disarm": true});
    hold_during_cast(e, SKILL, disarm);
    let (at, speed, atk) = (cast.at(e, ENHANCE), p.speed, p.atk);
    on_skill_event(b, i, SKILL, at, move |b| enhance(b.actor_mut(i), speed, atk));
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| tick(b, i, a.config::<Params>().unwrap())),
    ..Hooks::EMPTY
};
