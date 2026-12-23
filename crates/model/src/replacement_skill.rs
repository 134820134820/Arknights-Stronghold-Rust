//! Skills that replace the owner's next attack (table in replacement_skill_table.rs).

#[rustfmt::skip]
#[path = "replacement_skill_table.rs"]
mod table;

/// When a replacement skill spends its SP and takes the next attack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Register {
    /// At the attack: the attack that comes with the SP full and the skill usable is the ability.
    AtAttack,
    /// On the skill tick whose trigger finds targets with the SP full: the SP goes and the ability waits for the
    /// attack cooldown, then takes the attack's place.
    OnTick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub register: Register,
    /// A registered skill whose trigger finds nothing at the attack unregisters, its SP gone; else it waits.
    pub cancel_if_search_failed: bool,
    /// The SP comes back when the ability ends without its spell for want of a target.
    pub recover_sp_if_target_dead: bool,
    /// Frames from one search of the trigger to the next: 5 when it looks for tiles, 3 when it
    /// looks for units, 0 without a trigger.
    pub search_period: u32,
}

pub fn replacement(skill: &str) -> Option<Replacement> {
    table::SKILLS.iter().find(|(s, _)| *s == skill).map(|e| e.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // skchr_ebnhlz_2 looks for a target tile on the tick, is cancelled when the search fails and gets its SP
    // back when the target is dead; skchr_halo_1 waits for the attack.
    #[test]
    fn a_triggered_replacement_skill_registers_on_the_tick() {
        assert_eq!(
            replacement("skchr_ebnhlz_2"),
            Some(Replacement {
                register: Register::OnTick,
                cancel_if_search_failed: true,
                recover_sp_if_target_dead: true,
                search_period: 5
            })
        );
        assert_eq!(
            replacement("skchr_halo_1").map(|r| r.register),
            Some(Register::AtAttack)
        );
        // searches for a target at the default period of 3 ticks
        assert_eq!(
            replacement("skchr_bldsk_1").map(|r| (r.register, r.search_period)),
            Some((Register::OnTick, 3))
        );
        assert_eq!(replacement("skchr_turdus_2"), None);
    }
}
