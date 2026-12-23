//! Block volumes of the enemies that take more than one block.
//!
//! A unit blocks an enemy only while the volumes it already blocks plus this one stay within its block
//! count. So an enemy of volume 2 ("only blocked by units that block two or more") passes a unit that
//! blocks one. A volume written by the level comes first, see `wave_content.rs`.

/// (enemy id, block volume), sorted by id.
pub const ENEMY_BLOCK_VOLUME: [(&str, f64); 7] = [
    ("enemy_10123_uareap", 3.0),
    ("enemy_1111_ucommd_2", 2.0),
    ("enemy_1302_ymtro_2", 4.0),
    ("enemy_1309_mhboar_2", 2.0),
    ("enemy_1320_wdrrl_2", 3.0),
    ("enemy_2124_dyjsfg", 3.0),
    ("enemy_9023_acdums", 2.0),
];

/// The enemy's block volume where the level writes none.
pub fn enemy_block_volume(key: &str) -> f64 {
    ENEMY_BLOCK_VOLUME
        .binary_search_by(|(id, _)| (*id).cmp(key))
        .map_or(1., |i| ENEMY_BLOCK_VOLUME[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_reads_the_volumes() {
        assert!(ENEMY_BLOCK_VOLUME.windows(2).all(|w| w[0].0 < w[1].0));
        // enemy_9023_acdums: "only blocked by units that block two or more".
        assert_eq!(enemy_block_volume("enemy_9023_acdums"), 2.);
        assert_eq!(enemy_block_volume("enemy_1111_ucommd_2"), 2.);
        assert_eq!(enemy_block_volume("enemy_10123_uareap"), 3.);
        assert_eq!(enemy_block_volume("enemy_1007_slime"), 1.);
    }
}
