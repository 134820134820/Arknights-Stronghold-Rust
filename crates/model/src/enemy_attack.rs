//! Basic attacks in each mode, in and out of close combat.
use crate::wave_content::{AttackTiming, Retarget, ShotWait};

const fn clip(
    t: f64, event: Option<f64>, max_scale: f64, interrupt: bool, slowed: bool, select: u8, aim: Retarget,
    later: Option<(f64, f64)>, group: bool,
) -> AttackTiming {
    AttackTiming {
        t, s: 1., event, follow: [None; 2], trigger_delta: None, mode_volley: None, from_animation: false,
        whole_interval: false, wait: true, max_scale, pre_delay: 0., min_post_delay: 0., cycle: true, interrupt,
        back: None, down: None, channel: None, pick: [None; 3], select, aim, three: None, reload: None, slowed, later,
        group, projectile: None, bound: false, shot_wait: ShotWait::No, no_target: false, close: false,
    }
}

/// The attack of one mode while unblocked and while blocked. A missing one is the same as the other.
pub type ModeAttacks = (Option<AttackTiming>, Option<AttackTiming>);

/// (enemy id, its modes from the default one on), sorted by id. A mode with neither attack, or past the end, has the
/// attacks of the default mode, and the default mode those of the season pack.
pub const ENEMY_ATTACKS: [(&str, &[ModeAttacks]); 61] = [
    ("enemy_10018_sgrobh", &[
        (Some(clip(1.6333333, Some(1.0), 1.0, false, true, 1, Retarget::Keep, None, false)), None),
        (Some(clip(2.5, Some(1.0), 1.0, false, true, 1, Retarget::Keep, None, false)), None),
    ]),
    ("enemy_10027_vtsk", &[
        (Some(clip(2.0, Some(1.1333333), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_10031_cnvsld", &[
        (None, Some(clip(1.0, Some(0.36666667), 1.0, false, true, 1, Retarget::Input, None, false))),
    ]),
    ("enemy_10034_cnvsax", &[
        (None, None),
        (Some(clip(1.0, Some(0.6), 1.0, false, true, 1, Retarget::Input, None, false)), None),
    ]),
    ("enemy_10044_wintun", &[
        (None, None),
        (Some(clip(1.2, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_10081_mpplai", &[
        (None, None),
        (None, Some(clip(2.0, Some(0.6666667), -1.0, false, true, 0, Retarget::Search, None, false))),
        (None, None),
        (Some(clip(1.6666666, Some(0.6666667), 1.0, false, true, 1, Retarget::Search, None, false)), None),
    ]),
    ("enemy_10094_crstf", &[
        (None, Some(clip(1.0, Some(0.36666667), 1.0, false, true, 1, Retarget::Input, None, false))),
    ]),
    ("enemy_10098_crhro", &[
        (Some(clip(1.8333334, Some(0.43333334), 1.0, false, true, 1, Retarget::Input, None, false)), None),
        (Some(clip(2.0, Some(0.6666667), 1.0, false, true, 1, Retarget::Search, None, false)), None),
    ]),
    ("enemy_10099_crvln", &[
        (Some(clip(1.4333333, Some(0.6), 1.0, false, true, 1, Retarget::Input, None, false)), None),
        (Some(clip(1.4333333, Some(0.6), 1.0, false, true, 1, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1010_demon", &[
        (None, Some(clip(1.5, Some(0.9), 1.0, false, true, 0, Retarget::Search, Some((1.1, 0.5)), false))),
    ]),
    ("enemy_1010_demon_2", &[
        (None, Some(clip(1.5, Some(0.9), 1.0, false, true, 0, Retarget::Search, Some((1.1, 0.5)), false))),
    ]),
    ("enemy_10118_ymgprc", &[
        (None, Some(clip(2.5666666, Some(0.8333333), 1.0, false, true, 0, Retarget::Search, None, false).then_at(1.2333333))),
    ]),
    ("enemy_10123_uareap", &[
        (Some(clip(2.0, Some(0.73333335), 1.0, false, true, 1, Retarget::Keep, None, false)), Some(clip(2.0, Some(0.73333335), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_10124_uashld_2", &[
        (Some(clip(1.9666667, Some(0.7), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.7, Some(0.93333334), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_10138_xdsnow", &[
        (None, Some(clip(1.5666667, Some(0.7), 1.0, false, true, 1, Retarget::Input, None, false))),
    ]),
    ("enemy_10141_xdpeng_2", &[
        (Some(clip(1.6666666, Some(0.8333333), 1.0, false, true, 1, Retarget::Keep, None, false)), None),
    ]),
    ("enemy_10162_mnctpt", &[
        (Some(clip(3.0, Some(2.4), 1.0, false, true, 0, Retarget::Search, None, true)), None),
    ]),
    ("enemy_1019_jshoot", &[
        (Some(clip(1.0, Some(0.53333336), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.0, Some(0.53333336), 1.1, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1019_jshoot_2", &[
        (Some(clip(1.0, Some(0.53333336), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.0, Some(0.53333336), 1.1, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1023_jmage", &[
        (Some(clip(1.2, Some(0.6333333), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.2, Some(0.6333333), 1.1, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1111_ucommd_2", &[
        (Some(clip(1.1666666, Some(0.56666666), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.1666666, Some(0.6), 1.1, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1112_emppnt", &[
        (Some(clip(1.1666666, Some(0.33333334), 1.0, false, true, 1, Retarget::Keep, None, false)), None),
    ]),
    ("enemy_1112_emppnt_2", &[
        (Some(clip(1.1666666, Some(0.33333334), 1.0, false, true, 1, Retarget::Keep, None, false)), None),
    ]),
    ("enemy_1119_vofsd", &[
        (None, None),
        (None, None),
        (None, Some(clip(0.93333334, Some(0.5), 1.1, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1158_divman", &[
        (None, None),
        (Some(clip(0.96666664, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1172_dugago", &[
        (None, None),
        (None, None),
        (Some(clip(1.5, Some(0.76666665), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1172_dugago_2", &[
        (None, None),
        (None, None),
        (Some(clip(1.5, Some(0.76666665), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1213_mtrsnp", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.0, Some(0.53333336), 1.0, false, true, 0, Retarget::Search, None, false))),
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1216_cansld", &[
        (None, None),
        (Some(clip(2.5, Some(1.3333334), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1219_mtrbty", &[
        (None, None),
        (Some(clip(1.0, Some(0.4), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1254_lypa_2", &[
        (None, Some(clip(0.6666667, Some(0.16666667), 1.0, false, true, 0, Retarget::Search, None, true))),
    ]),
    ("enemy_1272_nhtank", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.0, Some(0.36666667), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1272_nhtank_2", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.0, Some(0.36666667), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1288_duskls", &[
        (None, None),
        (None, Some(clip(1.0, None, -1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1288_duskls_2", &[
        (None, None),
        (None, Some(clip(1.0, None, -1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1292_duskld", &[
        (None, None),
        (None, Some(clip(1.0, None, -1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1360_dfello", &[
        (Some(clip(1.0, Some(0.3), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.0, Some(0.4), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1361_dthrow", &[
        (Some(clip(1.9, Some(1.0), 1.0, false, true, 0, Retarget::Search, None, true)), Some(clip(1.9, Some(1.0), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1361_dthrow_2", &[
        (Some(clip(1.9, Some(1.0), 1.0, false, true, 0, Retarget::Search, None, true)), Some(clip(1.9, Some(1.0), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1388_wingnt", &[
        (None, None),
        (None, Some(clip(1.4333333, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1388_wingnt_2", &[
        (None, None),
        (None, Some(clip(1.4333333, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1401_pogpro_2", &[
        (None, Some(clip(1.0666667, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1434_dsshel", &[
        (None, Some(clip(1.6666666, None, 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1439_dslntf", &[
        (None, None),
        (None, Some(clip(1.7666667, Some(0.53333336), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1439_dslntf_2", &[
        (None, None),
        (None, Some(clip(1.7666667, Some(0.53333336), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1500_skulsr", &[
        (Some(clip(1.1, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(2.5666666, Some(1.7666667), -1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1512_mcmstr", &[
        (Some(clip(1.5, Some(0.7), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.5, Some(0.56666666), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1516_jakill", &[
        (None, None),
        (None, Some(clip(1.0, Some(0.56666666), -1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_1517_xi", &[
        (Some(clip(1.0, Some(0.5), 1.0, false, false, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_1525_blkswb", &[
        (None, None),
        (Some(AttackTiming { trigger_delta: Some((0.0, 1)), ..clip(1.5333333, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false) }), None),
    ]),
    ("enemy_1535_wlfmster", &[
        (None, Some(clip(1.4333333, Some(0.46666667), 1.0, false, true, 0, Retarget::Search, None, false))),
        (Some(clip(2.0, Some(0.6333333), -1.0, false, true, 0, Retarget::Search, None, false).then_at(0.93333334)), None),
    ]),
    ("enemy_2005_axetro", &[
        (Some(clip(1.5666667, Some(0.8333333), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.1, Some(0.43333334), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_2008_flking", &[
        (Some(clip(1.4, Some(0.6333333), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.1, Some(0.43333334), 1.0, false, true, 0, Retarget::Search, None, true))),
    ]),
    ("enemy_2048_smgrd", &[
        (Some(clip(2.1666667, Some(1.0333333), 1.0, false, true, 0, Retarget::Search, None, false)), Some(clip(1.8333334, Some(0.93333334), 1.0, false, true, 0, Retarget::Search, None, false))),
    ]),
    ("enemy_2135_shkrbt", &[
        (Some(clip(1.3, Some(0.43333334), 1.0, false, false, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_9008_acbunn", &[
        (None, None),
        (Some(clip(1.5, Some(0.73333335), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_9021_acduml", &[
        (Some(clip(3.3333333, Some(0.8333333), 1.0, false, true, 0, Retarget::Search, None, true)), None),
    ]),
    ("enemy_9021_acduml_2", &[
        (Some(clip(3.3333333, Some(0.8333333), 1.0, false, true, 0, Retarget::Search, None, true)), None),
    ]),
    ("enemy_9022_acdumm", &[
        (Some(clip(1.8333334, Some(0.5), 1.0, false, false, 0, Retarget::Search, None, true)), None),
    ]),
    ("enemy_9024_acsgnt", &[
        (None, None),
        (Some(clip(2.0, Some(0.8), 1.0, false, true, 0, Retarget::Search, None, false)), None),
    ]),
    ("enemy_9033_acdeer", &[
        (Some(clip(3.0, Some(1.0), 1.0, false, true, 1, Retarget::Keep, None, false)), None),
    ]),
];

/// The attacks of enemy `key`, by mode, where the season pack's single record is not enough.
pub fn enemy_attacks(key: &str) -> &'static [ModeAttacks] {
    ENEMY_ATTACKS.binary_search_by(|(id, _)| (*id).cmp(key)).map_or(&[], |i| ENEMY_ATTACKS[i].1)
}

/// The enemies (sorted) whose unblocked and blocked attacks are separate, each with a cooldown of its own, and
/// in which modes: bit `m` for mode `m`.
const OWN_COMBAT: [(&str, u8); 57] = [
    ("enemy_10018_sgrobh", 0b11),
    ("enemy_10027_vtsk", 0b1),
    ("enemy_10081_mpplai", 0b1000),
    ("enemy_10123_uareap", 0b1),
    ("enemy_10124_uashld_2", 0b1),
    ("enemy_10127_rkmbst_2", 0b11),
    ("enemy_10141_xdpeng_2", 0b1),
    ("enemy_10162_mnctpt", 0b1),
    ("enemy_1019_jshoot", 0b1),
    ("enemy_1019_jshoot_2", 0b1),
    ("enemy_1023_jmage", 0b1),
    ("enemy_1111_ucommd_2", 0b1),
    ("enemy_1213_mtrsnp", 0b1),
    ("enemy_1272_nhtank", 0b1),
    ("enemy_1272_nhtank_2", 0b1),
    ("enemy_1305_mhslim", 0b1),
    ("enemy_1305_mhslim_2", 0b1),
    ("enemy_1360_dfello", 0b1),
    ("enemy_1361_dthrow", 0b1),
    ("enemy_1361_dthrow_2", 0b1),
    ("enemy_1362_dfat", 0b1),
    ("enemy_1362_dfat_2", 0b1),
    ("enemy_1373_ltnhor", 0b11),
    ("enemy_1373_ltnhor_2", 0b11),
    ("enemy_1376_ltndru", 0b11),
    ("enemy_1376_ltndru_2", 0b11),
    ("enemy_1403_gunsho", 0b1),
    ("enemy_1403_gunsho_2", 0b1),
    ("enemy_1404_msnip", 0b1),
    ("enemy_1409_bdguad_2", 0b1),
    ("enemy_1431_lrmzrd", 0b1),
    ("enemy_1431_lrmzrd_2", 0b1),
    ("enemy_1500_skulsr", 0b11),
    ("enemy_1512_mcmstr", 0b1),
    ("enemy_1535_wlfmster", 0b1),
    ("enemy_2003_rockman", 0b1),
    ("enemy_2005_axetro", 0b1),
    ("enemy_2008_flking", 0b11),
    ("enemy_2048_smgrd", 0b1),
    ("enemy_2050_smsha", 0b1),
    ("enemy_9008_acbunn", 0b11),
    ("enemy_9009_acfort", 0b1),
    ("enemy_9013_acstmk", 0b1),
    ("enemy_9013_acstmk_2", 0b1),
    ("enemy_9017_achunt", 0b1),
    ("enemy_9017_achunt_2", 0b1),
    ("enemy_9018_actrpa", 0b1),
    ("enemy_9019_actrpb", 0b1),
    ("enemy_9020_actrpc", 0b1),
    ("enemy_9024_acsgnt", 0b11),
    ("enemy_9025_aclts", 0b1),
    ("enemy_9026_acltm", 0b1),
    ("enemy_9029_acfnc", 0b11),
    ("enemy_9029_acfnc_2", 0b11),
    ("enemy_9034_acblk", 0b1),
    ("enemy_9037_aceel", 0b1),
    ("enemy_9037_aceel_2", 0b1),
];

pub fn own_combat_modes(key: &str) -> u8 {
    OWN_COMBAT.binary_search_by(|(id, _)| (*id).cmp(key)).map_or(0, |i| OWN_COMBAT[i].1)
}

/// The enemies (sorted) whose unblocked attack takes no flying unit, and in which modes: bit `m` for mode `m`.
const GROUND_ONLY: [(&str, u8); 61] = [
    ("enemy_10027_vtsk", 0b1),
    ("enemy_10081_mpplai", 0b1000),
    ("enemy_10084_hlegle", 0b1),
    ("enemy_10098_crhro", 0b1),
    ("enemy_10099_crvln", 0b1),
    ("enemy_10123_uareap", 0b1),
    ("enemy_10124_uashld_2", 0b1),
    ("enemy_10127_rkmbst_2", 0b11),
    ("enemy_10141_xdpeng_2", 0b1),
    ("enemy_1019_jshoot", 0b1),
    ("enemy_1019_jshoot_2", 0b1),
    ("enemy_1023_jmage", 0b1),
    ("enemy_1050_lslime", 0b1),
    ("enemy_1104_lfkght", 0b1),
    ("enemy_1104_lfkght_3", 0b1),
    ("enemy_1111_ucommd_2", 0b1),
    ("enemy_1133_harchn", 0b1),
    ("enemy_1133_harchn_2", 0b1),
    ("enemy_1158_divman", 0b11),
    ("enemy_1162_magmot", 0b1),
    ("enemy_1168_dumage", 0b1),
    ("enemy_1168_dumage_2", 0b1),
    ("enemy_1172_dugago", 0b100),
    ("enemy_1172_dugago_2", 0b100),
    ("enemy_1183_mlasrt", 0b1),
    ("enemy_1203_sfhu", 0b1),
    ("enemy_1203_sfhu_2", 0b1),
    ("enemy_1213_mtrsnp", 0b11),
    ("enemy_1216_cansld", 0b10),
    ("enemy_1219_mtrbty", 0b10),
    ("enemy_1224_dsuply", 0b1),
    ("enemy_1224_dsuply_2", 0b1),
    ("enemy_1252_lysytb_2", 0b1),
    ("enemy_1272_nhtank", 0b1),
    ("enemy_1272_nhtank_2", 0b1),
    ("enemy_1283_sgkill", 0b1),
    ("enemy_1283_sgkill_2", 0b1),
    ("enemy_1427_lrnazg", 0b1),
    ("enemy_1429_lrwzrd", 0b1),
    ("enemy_1429_lrwzrd_2", 0b1),
    ("enemy_1436_dsdivi", 0b1),
    ("enemy_1436_dsdivi_2", 0b1),
    ("enemy_1500_skulsr", 0b11),
    ("enemy_1501_demonk", 0b1),
    ("enemy_1504_cqbw", 0b11),
    ("enemy_1509_mousek", 0b11),
    ("enemy_1512_mcmstr", 0b1),
    ("enemy_1516_jakill", 0b1),
    ("enemy_1517_xi", 0b11),
    ("enemy_1535_wlfmster", 0b10),
    ("enemy_2005_axetro", 0b1),
    ("enemy_2008_flking", 0b11),
    ("enemy_2025_syufo", 0b1),
    ("enemy_2135_shkrbt", 0b1),
    ("enemy_9008_acbunn", 0b11),
    ("enemy_9024_acsgnt", 0b10),
    ("enemy_9025_aclts", 0b1),
    ("enemy_9026_acltm", 0b1),
    ("enemy_9029_acfnc", 0b11),
    ("enemy_9029_acfnc_2", 0b11),
    ("enemy_9034_acblk", 0b1),
];

pub fn ground_only_modes(key: &str) -> u8 {
    GROUND_ONLY.binary_search_by(|(id, _)| (*id).cmp(key)).map_or(0, |i| GROUND_ONLY[i].1)
}

/// The projectiles of the attacks of one mode, unblocked and blocked; None strikes without one.
pub type ModeShots = (Option<&'static str>, Option<&'static str>);

/// (enemy id, its modes from the default one on), sorted by id; the enemies not listed throw nothing.
const SHOTS: [(&str, &[ModeShots]); 100] = [
    ("enemy_10018_sgrobh", &[(Some("projectile_enemy_sgrobh_1"), Some("projectile_enemy_sgrobh_1")), (Some("projectile_enemy_sgrobh_2"), Some("projectile_enemy_sgrobh_2"))]),
    ("enemy_10027_vtsk", &[(Some("projectile_enemy_vtsk"), None)]),
    ("enemy_10081_mpplai", &[(None, None), (None, None), (None, None), (Some("projectile_enemy_mpplai"), Some("projectile_enemy_mpplai"))]),
    ("enemy_10084_hlegle", &[(Some("projectile_enemy_hlegle"), Some("projectile_enemy_hlegle"))]),
    ("enemy_10098_crhro", &[(Some("projectile_enemy_crhro"), Some("projectile_enemy_crhro")), (Some("projectile_enemy_crhro"), Some("projectile_enemy_crhro"))]),
    ("enemy_10099_crvln", &[(Some("projectile_enemy_crvln"), Some("projectile_enemy_crvln")), (Some("projectile_enemy_crvln"), Some("projectile_enemy_crvln"))]),
    ("enemy_10122_uacann_2", &[(Some("projectile_enemy_uacann"), Some("projectile_enemy_uacann"))]),
    ("enemy_10123_uareap", &[(Some("projectile_enemy_uareap"), None)]),
    ("enemy_10141_xdpeng_2", &[(Some("projectile_enemy_xdpeng"), Some("projectile_enemy_xdpeng")), (Some("projectile_enemy_xdpeng"), Some("projectile_enemy_xdpeng"))]),
    ("enemy_10162_mnctpt", &[(Some("projectile_enemy_mnctpt"), Some("projectile_enemy_mnctpt"))]),
    ("enemy_1019_jshoot", &[(Some("projectile_crossbow_big"), None)]),
    ("enemy_1019_jshoot_2", &[(Some("projectile_crossbow_big"), None)]),
    ("enemy_1023_jmage", &[(Some("projectile_enemy_magic_ball"), None)]),
    ("enemy_1041_lazerd", &[(Some("projectile_lazerd"), Some("projectile_lazerd"))]),
    ("enemy_1041_lazerd_2", &[(Some("projectile_lazerd_2"), Some("projectile_lazerd_2"))]),
    ("enemy_1050_lslime", &[(Some("projectile_lslime"), Some("projectile_lslime"))]),
    ("enemy_1111_ucommd_2", &[(Some("projectile_enemy_ucommd"), None)]),
    ("enemy_1112_emppnt", &[(Some("projectile_enemy_emppnt"), Some("projectile_enemy_emppnt"))]),
    ("enemy_1112_emppnt_2", &[(Some("projectile_enemy_emppnt"), Some("projectile_enemy_emppnt"))]),
    ("enemy_1133_harchn", &[(Some("projectile_enemy_harchn_attack"), Some("projectile_enemy_harchn_attack"))]),
    ("enemy_1133_harchn_2", &[(Some("projectile_enemy_harchn_attack"), Some("projectile_enemy_harchn_attack"))]),
    ("enemy_1158_divman", &[(Some("projectile_enemy_divman"), Some("projectile_enemy_divman")), (Some("projectile_enemy_divman"), Some("projectile_enemy_divman"))]),
    ("enemy_1161_tidmag", &[(Some("projectile_enemy_tidmag"), Some("projectile_enemy_tidmag"))]),
    ("enemy_1161_tidmag_2", &[(Some("projectile_enemy_tidmag"), Some("projectile_enemy_tidmag"))]),
    ("enemy_1162_magmot", &[(Some("projectile_enemy_magmot"), Some("projectile_enemy_magmot"))]),
    ("enemy_1168_dumage", &[(Some("projectile_enemy_dumage"), Some("projectile_enemy_dumage"))]),
    ("enemy_1168_dumage_2", &[(Some("projectile_enemy_dumage"), Some("projectile_enemy_dumage"))]),
    ("enemy_1172_dugago", &[(None, None), (None, None), (Some("projectile_enemy_dugago"), Some("projectile_enemy_dugago")), (None, None)]),
    ("enemy_1172_dugago_2", &[(None, None), (None, None), (Some("projectile_enemy_dugago"), Some("projectile_enemy_dugago")), (None, None)]),
    ("enemy_1183_mlasrt", &[(Some("projectile_enemy_mlasrt"), Some("projectile_enemy_mlasrt"))]),
    ("enemy_1203_sfhu", &[(Some("projectile_enemy_sfhu"), Some("projectile_enemy_sfhu"))]),
    ("enemy_1203_sfhu_2", &[(Some("projectile_enemy_sfhu"), Some("projectile_enemy_sfhu"))]),
    ("enemy_1213_mtrsnp", &[(Some("projectile_enemy_mtrsnp"), None), (Some("projectile_enemy_mtrsnp_headshot"), Some("projectile_enemy_mtrsnp_headshot"))]),
    ("enemy_1216_cansld", &[(None, None), (Some("projectile_enemy_cansld"), Some("projectile_enemy_cansld"))]),
    ("enemy_1219_mtrbty", &[(None, None), (Some("projectile_enemy_mtrbty"), Some("projectile_enemy_mtrbty"))]),
    ("enemy_1224_dsuply", &[(Some("projectile_enemy_dsuply"), Some("projectile_enemy_dsuply"))]),
    ("enemy_1224_dsuply_2", &[(Some("projectile_enemy_dsuply"), Some("projectile_enemy_dsuply"))]),
    ("enemy_1225_dkmage", &[(Some("projectile_enemy_dkmage"), Some("projectile_enemy_dkmage"))]),
    ("enemy_1225_dkmage_2", &[(Some("projectile_enemy_dkmage"), Some("projectile_enemy_dkmage"))]),
    ("enemy_1252_lysytb_2", &[(Some("projectile_enemy_magic_ball"), Some("projectile_enemy_magic_ball"))]),
    ("enemy_1269_nhfly", &[(Some("projectile_enemy_nhfly"), Some("projectile_enemy_nhfly")), (Some("projectile_enemy_nhfly"), Some("projectile_enemy_nhfly"))]),
    ("enemy_1272_nhtank", &[(Some("projectile_enemy_nhtank"), None)]),
    ("enemy_1272_nhtank_2", &[(Some("projectile_enemy_nhtank"), None)]),
    ("enemy_1273_stmgun_2", &[(Some("projectile_enemy_stmgun"), Some("projectile_enemy_stmgun"))]),
    ("enemy_1275_dwlock_2", &[(Some("projectile_enemy_dwlock"), Some("projectile_enemy_dwlock"))]),
    ("enemy_1283_sgkill", &[(Some("projectile_enemy_sgkill"), Some("projectile_enemy_sgkill"))]),
    ("enemy_1283_sgkill_2", &[(Some("projectile_enemy_sgkill"), Some("projectile_enemy_sgkill"))]),
    ("enemy_1305_mhslim", &[(Some("projectile_enemy_mhslim"), Some("projectile_enemy_mhslim"))]),
    ("enemy_1305_mhslim_2", &[(Some("projectile_enemy_mhslim"), Some("projectile_enemy_mhslim"))]),
    ("enemy_1360_dfello", &[(Some("projectile_enemy_dfello"), None)]),
    ("enemy_1361_dthrow", &[(Some("projectile_enemy_dthrow"), Some("projectile_enemy_dthrow"))]),
    ("enemy_1361_dthrow_2", &[(Some("projectile_enemy_dthrow"), Some("projectile_enemy_dthrow"))]),
    ("enemy_1373_ltnhor", &[(Some("projectile_enemy_ltnhor"), Some("projectile_enemy_ltnhor")), (Some("projectile_enemy_ltnhor_enthu"), Some("projectile_enemy_ltnhor_enthu"))]),
    ("enemy_1373_ltnhor_2", &[(Some("projectile_enemy_ltnhor"), Some("projectile_enemy_ltnhor")), (Some("projectile_enemy_ltnhor_enthu"), Some("projectile_enemy_ltnhor_enthu"))]),
    ("enemy_1376_ltndru", &[(Some("projectile_enemy_ltndru"), Some("projectile_enemy_ltndru")), (Some("projectile_enemy_ltndru"), Some("projectile_enemy_ltndru"))]),
    ("enemy_1376_ltndru_2", &[(Some("projectile_enemy_ltndru"), Some("projectile_enemy_ltndru")), (Some("projectile_enemy_ltndru"), Some("projectile_enemy_ltndru"))]),
    ("enemy_1388_wingnt", &[(Some("projectile_enemy_wingnt"), Some("projectile_enemy_wingnt")), (None, None)]),
    ("enemy_1388_wingnt_2", &[(Some("projectile_enemy_wingnt"), Some("projectile_enemy_wingnt")), (None, None)]),
    ("enemy_1389_winbab_2", &[(Some("projectile_enemy_winbab"), Some("projectile_enemy_winbab"))]),
    ("enemy_1407_hummbd", &[(Some("projectile_enemy_hummbd"), Some("projectile_enemy_hummbd"))]),
    ("enemy_1427_lrnazg", &[(Some("projectile_enemy_lrnazg"), Some("projectile_enemy_lrnazg")), (Some("projectile_enemy_lrnazg"), Some("projectile_enemy_lrnazg"))]),
    ("enemy_1429_lrwzrd", &[(Some("projectile_enemy_lrwzrd_1"), Some("projectile_enemy_lrwzrd_1"))]),
    ("enemy_1429_lrwzrd_2", &[(Some("projectile_enemy_lrwzrd_1"), Some("projectile_enemy_lrwzrd_1"))]),
    ("enemy_1435_dsflys", &[(Some("projectile_enemy_dsflys"), Some("projectile_enemy_dsflys"))]),
    ("enemy_1436_dsdivi", &[(Some("projectile_enemy_dsdivi"), Some("projectile_enemy_dsdivi"))]),
    ("enemy_1436_dsdivi_2", &[(Some("projectile_enemy_dsdivi"), Some("projectile_enemy_dsdivi"))]),
    ("enemy_1500_skulsr", &[(Some("projectile_skulsr"), None), (Some("projectile_skulsr"), None)]),
    ("enemy_1504_cqbw", &[(Some("projectile_enemy_cqbw"), Some("projectile_enemy_cqbw")), (Some("projectile_enemy_cqbw"), Some("projectile_enemy_cqbw"))]),
    ("enemy_1509_mousek", &[(Some("projectile_mousek"), Some("projectile_mousek")), (Some("projectile_mousek"), Some("projectile_mousek"))]),
    ("enemy_1512_mcmstr", &[(Some("projectile_enemy_mcmstr"), None), (Some("projectile_enemy_mcmstr"), None)]),
    ("enemy_1513_dekght_2", &[(Some("projectile_enemy_dekght"), Some("projectile_enemy_dekght"))]),
    ("enemy_1516_jakill", &[(Some("projectile_enemy_jakill"), Some("projectile_enemy_jakill")), (None, None)]),
    ("enemy_1517_xi", &[(Some("projectile_enemy_xi"), Some("projectile_enemy_xi")), (Some("projectile_enemy_xi"), Some("projectile_enemy_xi"))]),
    ("enemy_2005_axetro", &[(Some("projectile_enemy_axetro"), None)]),
    ("enemy_2008_flking", &[(Some("projectile_enemy_flking"), None), (Some("projectile_enemy_flking"), None)]),
    ("enemy_2025_syufo", &[(Some("projectile_enemy_syufo"), Some("projectile_enemy_syufo")), (None, None)]),
    ("enemy_2050_smsha", &[(Some("projectile_enemy_smsha"), Some("projectile_enemy_smsha"))]),
    ("enemy_9008_acbunn", &[(Some("projectile_enemy_acbunn"), Some("projectile_enemy_acbunn")), (Some("projectile_enemy_acbunn"), Some("projectile_enemy_acbunn"))]),
    ("enemy_9009_acfort", &[(Some("projectile_enemy_acfort"), Some("projectile_enemy_acfort"))]),
    ("enemy_9012_acloon", &[(Some("projectile_enemy_acloon"), Some("projectile_enemy_acloon")), (Some("projectile_enemy_acloon"), Some("projectile_enemy_acloon")), (Some("projectile_enemy_acloon"), Some("projectile_enemy_acloon"))]),
    ("enemy_9013_acstmk", &[(Some("projectile_enemy_acstmk"), Some("projectile_enemy_acstmk"))]),
    ("enemy_9013_acstmk_2", &[(Some("projectile_enemy_acstmk"), Some("projectile_enemy_acstmk"))]),
    ("enemy_9017_achunt", &[(Some("projectile_enemy_achunt"), Some("projectile_enemy_achunt")), (Some("projectile_enemy_achunt"), Some("projectile_enemy_achunt"))]),
    ("enemy_9017_achunt_2", &[(Some("projectile_enemy_achunt"), Some("projectile_enemy_achunt")), (Some("projectile_enemy_achunt"), Some("projectile_enemy_achunt"))]),
    ("enemy_9018_actrpa", &[(Some("projectile_enemy_actrpc"), Some("projectile_enemy_actrpc")), (Some("projectile_enemy_actrpc"), Some("projectile_enemy_actrpc"))]),
    ("enemy_9019_actrpb", &[(Some("projectile_enemy_actrpc"), Some("projectile_enemy_actrpc")), (Some("projectile_enemy_actrpc"), Some("projectile_enemy_actrpc"))]),
    ("enemy_9020_actrpc", &[(Some("projectile_enemy_actrpc"), Some("projectile_enemy_actrpc")), (Some("projectile_enemy_actrpc"), Some("projectile_enemy_actrpc"))]),
    ("enemy_9021_acduml", &[(Some("projectile_enemy_acduml"), Some("projectile_enemy_acduml"))]),
    ("enemy_9021_acduml_2", &[(Some("projectile_enemy_acduml"), Some("projectile_enemy_acduml"))]),
    ("enemy_9022_acdumm", &[(Some("projectile_enemy_acdumm"), Some("projectile_enemy_acdumm"))]),
    ("enemy_9024_acsgnt", &[(Some("projectile_enemy_acsgnt"), Some("projectile_enemy_acsgnt")), (None, None)]),
    ("enemy_9026_acltm", &[(Some("projectile_enemy_acltm"), Some("projectile_enemy_acltm"))]),
    ("enemy_9029_acfnc", &[(Some("projectile_enemy_acfnc"), Some("projectile_enemy_acfnc")), (Some("projectile_enemy_acfnc"), Some("projectile_enemy_acfnc"))]),
    ("enemy_9029_acfnc_2", &[(Some("projectile_enemy_acfnc_2"), Some("projectile_enemy_acfnc_2")), (Some("projectile_enemy_acfnc_2"), Some("projectile_enemy_acfnc_2"))]),
    ("enemy_9032_aclionk", &[(Some("projectile_enemy_vtlionk"), Some("projectile_enemy_vtlionk")), (Some("projectile_enemy_vtlionk"), Some("projectile_enemy_vtlionk"))]),
    ("enemy_9033_acdeer", &[(Some("projectile_enemy_smdeer"), Some("projectile_enemy_smdeer"))]),
    ("enemy_9034_acblk", &[(Some("projectile_enemy_acblk"), Some("projectile_enemy_acblk"))]),
    ("enemy_9035_acspider", &[(Some("projectile_enemy_acspider"), Some("projectile_enemy_acspider"))]),
    ("enemy_9035_acspider_2", &[(Some("projectile_enemy_acspider_2"), Some("projectile_enemy_acspider_2"))]),
    ("enemy_9037_aceel_2", &[(Some("projectile_enemy_aceel"), Some("projectile_enemy_aceel"))]),
];

pub fn shots(key: &str) -> &'static [ModeShots] {
    SHOTS.binary_search_by(|(id, _)| (*id).cmp(key)).map_or(&[], |i| SHOTS[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_holds_both_attacks() {
        assert!(ENEMY_ATTACKS.windows(2).all(|w| w[0].0 < w[1].0));
        let (free, blocked) = enemy_attacks("enemy_1500_skulsr")[0];
        assert_eq!((free.unwrap().event, blocked.unwrap().event), (Some(0.46666667), Some(1.7666667)));
        assert!(enemy_attacks("enemy_1007_slime").is_empty());
        assert!(OWN_COMBAT.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!((own_combat_modes("enemy_9017_achunt"), own_combat_modes("enemy_1007_slime")), (1, 0));
        assert!(GROUND_ONLY.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(SHOTS.windows(2).all(|w| w[0].0 < w[1].0));
        for key in SHOTS.iter().flat_map(|(_, modes)| *modes).flat_map(|&(free, blocked)| [free, blocked]).flatten() {
            crate::projectile_flight::flight(key);
        }
    }
}
