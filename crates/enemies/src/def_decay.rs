use super::*;
#[derive(Debug, Default)]
struct Hits(u32);
pub(super) fn read(a: AbilityInput<'_>) -> (usize, f64, f64) {
    let max = a.talent_or("def_reduce.max_stack_cnt", 0.);
    (
        max as usize,
        a.talent_or("def_reduce.def", 0.) / max,
        a.talent_or("def_reduce.magic_resistance", 0.) / max,
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|b, i, a, _, _| {
        let &(max, def, res) = a.config::<(usize, f64, f64)>().unwrap();
        if max == 0 {
            return;
        }
        let e = b.actor_mut(i);
        let n = &mut e.content_mut().get_or_default::<Hits>().0;
        *n += 1;
        if *n < 2 {
            return;
        }
        let add = if *n == 2 { 2 } else { 1 };
        let old = e
            .buffs()
            .iter()
            .find(|f| f.key == "ab:defDecay")
            .map_or(0, |f| f.stacks);
        let mut f = Buff::new("ab:defDecay", json!({"defFlat":def,"resFlat":res}));
        f.stacks = (old + add).min(max);
        f.persist = true;
        e.put(f);
    }),
    ..Hooks::EMPTY
};
