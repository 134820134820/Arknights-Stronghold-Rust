// Shared helpers of the tier-3 kits.

// A funnel loses its damage ramp before launch when the attack drops its target.
pub(super) fn install_funnel_prune(hooks: &mut simcore_engine::engine::hooks::Hooks, owner: usize) {
    hooks
        .on_before_attack
        .on_owned(owner, -100, false, |b, i, targets, _, _| {
            if b.hook_owner() == Some(i)
                && b.actors()[i]
                    .funnel_target()
                    .is_some_and(|(target, _)| !targets.contains(&target))
            {
                b.actor_mut(i).set_funnel_target(None);
            }
        });
}
