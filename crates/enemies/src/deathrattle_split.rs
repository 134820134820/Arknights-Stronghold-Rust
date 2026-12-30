use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Split {
    count: usize,
    delay: f64,
    offset: f64,
}
impl Split {
    pub(super) fn from_input(input: &AbilityInput<'_>) -> Self {
        Self {
            // A fractional count, possible in battle-specific overrides, rounds up.
            count: input.talent_or("deathrattle.cnt", 0.).ceil().clamp(0., 8.) as usize,
            delay: input.talent_or("deathrattle.delay", 0.2),
            offset: input.talent_or("deathrattle.offset_bound", 0.2),
        }
    }
    pub(super) fn death(self, b: &mut Battle, i: usize) {
        if !b.actors()[i].flag(Flag::Silence) {
            b.replace_on_tile(i, self.delay, self.count, self.offset, true);
        }
    }
}
pub(super) fn read(input: AbilityInput<'_>) -> Split {
    Split::from_input(&input)
}
pub(super) const HOOKS: Hooks = Hooks {
    death: Some(|b, i, a, _| a.config::<Split>().unwrap().death(b, i)),
    requires_child: true,
    ..Hooks::EMPTY
};
