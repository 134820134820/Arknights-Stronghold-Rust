//! The basic attacks of enemies, unblocked and blocked. A generated table of the enemies whose attacks differ;
//! every other enemy keeps the one attack of the season pack.
use crate::wave_content::AttackTiming;

const fn clip(
    t: f64, event: Option<f64>, max_scale: f64, interrupt: bool, slowed: bool, select: u8, later: Option<(f64, f64)>,
) -> AttackTiming {
    AttackTiming {
        t, s: 1., event, follow: [None; 2], trigger_delta: None, mode_volley: None, from_animation: false,
        whole_interval: false, wait: true, max_scale, pre_delay: 0., min_post_delay: 0., cycle: true, interrupt,
        back: None, down: None, channel: None, pick: [None; 3], select, three: None, reload: None, slowed, later,
    }
}

/// The attack of one mode while unblocked and while blocked. A missing one is the same as the other.
pub type ModeAttacks = (Option<AttackTiming>, Option<AttackTiming>);

/// (enemy id, its modes from the default one on), sorted by id. A mode with neither attack, or past the end, has the
/// attacks of the default mode, and the default mode those of the season pack.
pub const ENEMY_ATTACKS: [(&str, &[ModeAttacks]); 60] = [
    ("enemy_10018_sgrobh", &[
        (Some(clip(1.633333, Some(1.0), 1.0, false, true, 1, None)), None),
        (Some(clip(2.5, Some(1.0), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_10027_vtsk", &[
        (Some(clip(2.0, Some(1.133333), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_10031_cnvsld", &[
        (None, Some(clip(1.0, Some(0.366667), 1.0, false, true, 1, None))),
    ]),
    ("enemy_10034_cnvsax", &[
        (None, None),
        (Some(clip(1.0, Some(0.6), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_10044_wintun", &[
        (None, None),
        (Some(clip(1.2, Some(0.466667), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_10081_mpplai", &[
        (None, None),
        (None, Some(clip(2.0, Some(0.666667), -1.0, false, true, 0, None))),
        (None, None),
        (Some(clip(1.666667, Some(0.666667), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_10094_crstf", &[
        (None, Some(clip(1.0, Some(0.366667), 1.0, false, true, 1, None))),
    ]),
    ("enemy_10098_crhro", &[
        (Some(clip(1.833333, Some(0.433333), 1.0, false, true, 1, None)), None),
        (Some(clip(2.0, Some(0.666667), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_10099_crvln", &[
        (Some(clip(1.433333, Some(0.6), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_1010_demon", &[
        (None, Some(clip(1.5, Some(0.9), 1.0, false, true, 0, Some((1.1, 0.5))))),
    ]),
    ("enemy_1010_demon_2", &[
        (None, Some(clip(1.5, Some(0.9), 1.0, false, true, 0, Some((1.1, 0.5))))),
    ]),
    ("enemy_10123_uareap", &[
        (Some(clip(2.0, Some(0.733333), 1.0, false, true, 1, None)), Some(clip(2.0, Some(0.733333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_10124_uashld_2", &[
        (Some(clip(1.966667, Some(0.7), 1.0, false, true, 0, None)), Some(clip(1.7, Some(0.933333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_10138_xdsnow", &[
        (None, Some(clip(1.566667, Some(0.7), 1.0, false, true, 1, None))),
    ]),
    ("enemy_10141_xdpeng_2", &[
        (Some(clip(1.666667, Some(0.833333), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_10162_mnctpt", &[
        (Some(clip(3.0, Some(2.4), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1019_jshoot", &[
        (Some(clip(1.0, Some(0.533333), 1.0, false, true, 0, None)), Some(clip(1.0, Some(0.533333), 1.1, false, true, 0, None))),
    ]),
    ("enemy_1019_jshoot_2", &[
        (Some(clip(1.0, Some(0.533333), 1.0, false, true, 0, None)), Some(clip(1.0, Some(0.533333), 1.1, false, true, 0, None))),
    ]),
    ("enemy_1023_jmage", &[
        (Some(clip(1.2, Some(0.633333), 1.0, false, true, 0, None)), Some(clip(1.2, Some(0.633333), 1.1, false, true, 0, None))),
    ]),
    ("enemy_1111_ucommd_2", &[
        (Some(clip(1.166667, Some(0.566667), 1.0, false, true, 0, None)), Some(clip(1.166667, Some(0.6), 1.1, false, true, 0, None))),
    ]),
    ("enemy_1112_emppnt", &[
        (Some(clip(1.166667, Some(0.333333), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_1112_emppnt_2", &[
        (Some(clip(1.166667, Some(0.333333), 1.0, false, true, 1, None)), None),
    ]),
    ("enemy_1119_vofsd", &[
        (None, None),
        (None, None),
        (None, Some(clip(0.933333, Some(0.5), 1.1, false, true, 0, None))),
    ]),
    ("enemy_1158_divman", &[
        (None, None),
        (Some(clip(0.966667, Some(0.466667), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1172_dugago", &[
        (None, None),
        (None, None),
        (Some(clip(1.5, Some(0.766667), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1172_dugago_2", &[
        (None, None),
        (None, None),
        (Some(clip(1.5, Some(0.766667), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1213_mtrsnp", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, None)), Some(clip(1.0, Some(0.533333), 1.0, false, true, 0, None))),
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1216_cansld", &[
        (None, None),
        (Some(clip(2.5, Some(1.333333), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1219_mtrbty", &[
        (None, None),
        (Some(clip(1.0, Some(0.4), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1254_lypa_2", &[
        (None, Some(clip(0.666667, Some(0.166667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1272_nhtank", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, None)), Some(clip(1.0, Some(0.366667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1272_nhtank_2", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, None)), Some(clip(1.0, Some(0.366667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1288_duskls", &[
        (None, None),
        (None, Some(clip(1.0, None, -1.0, false, true, 0, None))),
    ]),
    ("enemy_1288_duskls_2", &[
        (None, None),
        (None, Some(clip(1.0, None, -1.0, false, true, 0, None))),
    ]),
    ("enemy_1292_duskld", &[
        (None, None),
        (None, Some(clip(1.0, None, -1.0, false, true, 0, None))),
    ]),
    ("enemy_1360_dfello", &[
        (Some(clip(1.0, Some(0.3), 1.0, false, true, 0, None)), Some(clip(1.0, Some(0.4), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1361_dthrow", &[
        (Some(clip(1.9, Some(1.0), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1361_dthrow_2", &[
        (Some(clip(1.9, Some(1.0), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1388_wingnt", &[
        (None, None),
        (None, Some(clip(1.433333, Some(0.466667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1388_wingnt_2", &[
        (None, None),
        (None, Some(clip(1.433333, Some(0.466667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1401_pogpro_2", &[
        (None, Some(clip(1.066667, Some(0.466667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1434_dsshel", &[
        (None, Some(clip(1.666667, None, 1.0, false, true, 0, None))),
    ]),
    ("enemy_1439_dslntf", &[
        (None, None),
        (None, Some(clip(1.766667, Some(0.533333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1439_dslntf_2", &[
        (None, None),
        (None, Some(clip(1.766667, Some(0.533333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1500_skulsr", &[
        (Some(clip(1.1, Some(0.466667), 1.0, false, true, 0, None)), Some(clip(2.566667, Some(1.766667), -1.0, false, true, 0, None))),
    ]),
    ("enemy_1512_mcmstr", &[
        (Some(clip(1.5, Some(0.7), 1.0, false, true, 0, None)), Some(clip(1.5, Some(0.566667), 1.0, false, true, 0, None))),
    ]),
    ("enemy_1516_jakill", &[
        (None, None),
        (None, Some(clip(1.0, Some(0.566667), -1.0, false, true, 0, None))),
    ]),
    ("enemy_1517_xi", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, false, 0, None)), None),
    ]),
    ("enemy_1525_blkswb", &[
        (None, None),
        (Some(clip(1.533333, Some(0.466667), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_1535_wlfmster", &[
        (None, Some(clip(1.433333, Some(0.466667), 1.0, false, true, 0, None))),
        (Some(clip(2.0, Some(0.633333), -1.0, false, true, 0, None)), None),
    ]),
    ("enemy_2005_axetro", &[
        (Some(clip(1.566667, Some(0.833333), 1.0, false, true, 0, None)), Some(clip(1.1, Some(0.433333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_2008_flking", &[
        (Some(clip(1.4, Some(0.633333), 1.0, false, true, 0, None)), Some(clip(1.1, Some(0.433333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_2048_smgrd", &[
        (Some(clip(2.166667, Some(1.033333), 1.0, false, true, 0, None)), Some(clip(1.833333, Some(0.933333), 1.0, false, true, 0, None))),
    ]),
    ("enemy_2135_shkrbt", &[
        (Some(clip(1.3, Some(0.433333), 1.0, false, false, 0, None)), None),
    ]),
    ("enemy_9008_acbunn", &[
        (None, None),
        (Some(clip(1.5, Some(0.733333), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_9021_acduml", &[
        (Some(clip(3.333333, Some(0.833333), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_9021_acduml_2", &[
        (Some(clip(3.333333, Some(0.833333), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_9022_acdumm", &[
        (Some(clip(1.833333, Some(0.5), 1.0, false, false, 0, None)), None),
    ]),
    ("enemy_9024_acsgnt", &[
        (None, None),
        (Some(clip(2.0, Some(0.8), 1.0, false, true, 0, None)), None),
    ]),
    ("enemy_9033_acdeer", &[
        (Some(clip(3.0, Some(1.0), 1.0, false, true, 1, None)), None),
    ]),
];

/// The attacks of enemy `key`, by mode, where the season pack's single record is not enough.
pub fn enemy_attacks(key: &str) -> &'static [ModeAttacks] {
    ENEMY_ATTACKS.binary_search_by(|(id, _)| (*id).cmp(key)).map_or(&[], |i| ENEMY_ATTACKS[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_holds_both_attacks() {
        assert!(ENEMY_ATTACKS.windows(2).all(|w| w[0].0 < w[1].0));
        let (free, blocked) = enemy_attacks("enemy_1500_skulsr")[0];
        assert_eq!((free.unwrap().event, blocked.unwrap().event), (Some(0.466667), Some(1.766667)));
        assert!(enemy_attacks("enemy_1007_slime").is_empty());
    }
}
