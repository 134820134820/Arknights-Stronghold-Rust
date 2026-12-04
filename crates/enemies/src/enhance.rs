use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64, f64) {
    let bb = &a.skill("ForeverEnhance")["bb"];
    (
        a.talent_or("SkillTrigger.interval", 6.),
        num(bb, "move_speed_add", 0.),
        num(bb, "atk_add", 0.),
    )
}
#[derive(Debug, Default)]
struct Charge {
    elapsed: f64,
    spent: u32,
}
/// Each enhancement adds one stack and the
/// talent stops triggering once it reaches
/// max_stack_cnt, giving ten enhancements.
const MAX_STACKS: u32 = 10;

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let &(iv, speed, atk) = a.config::<(f64, f64, f64)>().unwrap();
        let e = b.actor_mut(i);
        let c = e.content_mut().get_or_default::<Charge>();
        if c.spent >= MAX_STACKS {
            return;
        }
        c.elapsed += DT;
        let mut n = 0;
        while n < 4 && c.spent < MAX_STACKS && (iv <= 0. || c.elapsed >= iv - 1e-9) {
            c.elapsed -= iv;
            c.spent += 1;
            n += 1;
            if iv <= 0. {
                break;
            }
        }
        if n > 0 {
            let stacks = e
                .buffs()
                .iter()
                .find(|v| v.key == "ab:enhance")
                .map_or(0, |f| f.stacks);
            let mut f = Buff::new("ab:enhance", json!({"atkPct":atk}));
            f.persist = true;
            f.stacks = (stacks + n).min(MAX_STACKS as usize);
            let layers = f.stacks as f64;
            e.put(f);
            // Each stack adds 0.2 to the movement-speed multiplier,
            // giving one factor of 1 + 0.2 times the stack count.
            let mut s = Buff::new("ab:enhanceSpeed", json!({"moveMul": 1. + speed * layers}));
            s.persist = true;
            e.put(s);
        }
    }),
    ..Hooks::EMPTY
};
