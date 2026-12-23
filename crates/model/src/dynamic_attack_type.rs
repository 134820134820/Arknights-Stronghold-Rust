//! Which attack abilities give their splash targets the splash attack type (table in
//! dynamic_attack_type_table.rs).
//!
//! Every character attack is a normal attack by default, and an area attack hits all its targets as
//! normal. Only the abilities listed here keep the main target normal and make every other target splash.

#[rustfmt::skip]
#[path = "dynamic_attack_type_table.rs"]
mod table;

/// Whether the attack ability `node` of `char_id` marks its splash targets as splash hits.
pub fn node(char_id: &str, node: &str) -> bool {
    table::NODES
        .iter()
        .any(|(c, n)| *c == char_id && *n == node)
}

#[cfg(test)]
mod tests {
    use super::*;

    // char_4058_pepe's attack has a separate splash part; char_4031_liesel's area attack does not.
    #[test]
    fn only_splash_damage_abilities_are_dynamic() {
        assert!(node("char_4058_pepe", "Modes/Default/Body/Attack"));
        assert!(node("char_1051_headb2", "Modes/Default/Body/Attack"));
        assert!(!node("char_4031_liesel", "Modes/Default/Body/Attack"));
        assert!(!node("char_4231_clemnt", "Modes/Default/Body/Attack"));
    }
}
