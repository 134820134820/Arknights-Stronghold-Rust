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
/// hlchgr_t[skill_trigger]: FilterByBuffStackCount hlchgr_t[stack_mark] LT _stackCountKey max_stack_cnt (talent
/// SkillTrigger.max_stack_cnt 10) before TriggerEnemySkill ForeverEnhance; each enhance adds one stack_mark (STACK,
/// maxStackCnt 100). So 10 enhancements.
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
            // hlchgr_t[attribute_storage]: AttributeModifierWithBB MOVE_SPEED FINAL_SCALER from bb move_speed, which starts
            // at 1 and gains move_speed_add per stack: one x(1 + 0.2 n) factor (moveMul), not a flat per stack.
            let mut s = Buff::new("ab:enhanceSpeed", json!({"moveMul": 1. + speed * layers}));
            s.persist = true;
            e.put(s);
        }
    }),
    ..Hooks::EMPTY
};
