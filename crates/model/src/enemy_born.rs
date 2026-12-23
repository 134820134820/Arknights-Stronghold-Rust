//! Entrance delays of enemies, for those whose delay is not zero.
//!
//! On appearing, the enemy plays its entrance and counts the delay down in fight seconds; only then does
//! it walk and attack. It can be blocked, targeted and hit meanwhile, and its ability cooldowns run.
//! Enemies whose delay depends on the tile they appear on are left out: none is in a season pack.

/// (enemy id, seconds), sorted by id.
pub const ENEMY_BORN_DELAY: [(&str, f64); 12] = [
    ("enemy_10027_vtsk", 1.333),
    ("enemy_10042_prtrop", 1.0),
    ("enemy_10042_prtrop_2", 1.0),
    ("enemy_10043_sailor", 1.0),
    ("enemy_1220_dzoms", 1.0),
    ("enemy_1220_dzoms_2", 1.0),
    ("enemy_1221_dzomg", 1.0),
    ("enemy_1221_dzomg_2", 1.0),
    ("enemy_1367_dseed", 1.0),
    ("enemy_2123_dyjsww", 0.1),
    ("enemy_9027_acfnca", 2.5),
    ("enemy_9028_acfncb", 1.0),
];

/// The born delay of enemy `key`, 0 for an enemy without one.
pub fn enemy_born_delay(key: &str) -> f64 {
    ENEMY_BORN_DELAY
        .binary_search_by(|(id, _)| (*id).cmp(key))
        .map_or(0., |i| ENEMY_BORN_DELAY[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_reads_the_season_s_enemies() {
        assert!(ENEMY_BORN_DELAY.windows(2).all(|w| w[0].0 < w[1].0));
        // 量变之械 and 冲击之械 (the parts of 械), and a Victorian elite of the ordinary rounds.
        assert_eq!(enemy_born_delay("enemy_9028_acfncb"), 1.);
        assert_eq!(enemy_born_delay("enemy_9027_acfnca"), 2.5);
        assert_eq!(enemy_born_delay("enemy_10027_vtsk"), 1.333);
        // The leaders themselves and the common escorts have none.
        for key in ["enemy_9013_acstmk", "enemy_9017_achunt", "enemy_9021_acduml", "enemy_1521_dslily", "enemy_1422_lrsldr"] {
            assert_eq!(enemy_born_delay(key), 0., "{key}");
        }
    }
}
