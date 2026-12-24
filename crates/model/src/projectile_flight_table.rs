// A generated table of the projectiles the kits name.
use crate::projectile_flight::AftershockTiming::{self, Apart, AtStop};

/// (projectile, speed, rebound, stay, life), sorted.
pub(crate) const FLIGHTS: &[(&str, f64, f64, f64, f64)] = &[
    ("projectile_chr_archet_s2", 10.0, 6.0, 0.0, 5.0),
    ("projectile_chr_brigid_s1", 15.0, 6.0, 0.01, 25.0),
    ("projectile_chr_clemnt_s3", 0.0, 0.0, 0.0, 10.0),
    ("projectile_chr_greyy2_s2", 8.0, 8.0, 9.0, 20.0),
    ("projectile_chr_gvial2_s2", 10.0, 10.0, 0.0, 5.0),
    ("projectile_chr_kalts2_s3_2", 3.5, 3.5, 0.0, 30.0),
    ("projectile_chr_liesel_s2_1", 0.0, 0.0, 0.0, 1.2),
    ("projectile_chr_liesel_s2_2", 0.0, 0.0, 0.0, 1.6),
    ("projectile_chr_liesel_s2_3", 0.0, 0.0, 0.0, 2.0),
    ("projectile_chr_nymph_s2", 10.0, 10.0, 0.33, 20.0),
    ("projectile_chr_phenxi_s3", 0.0, 0.0, 0.0, 0.7),
    ("projectile_chr_sleach_s3", 0.0, 0.0, 0.0, 10.0),
    ("projectile_chr_taraxa_s2_2", 5.0, 5.0, 0.0, 10.0),
    ("projectile_chr_wisdel_default", 10.0, 10.0, 0.15, 5.0),
    ("projectile_chr_wisdel_s1_shock", 10.0, 10.0, 0.5, 8.0),
    ("projectile_chr_wisdel_s1_shock2", 10.0, 10.0, 0.65, 8.0),
    ("projectile_enemy_acduml", 10.0, 10.0, 0.0, 10.0),
    ("projectile_enemy_acdumm", 10.0, 10.0, 0.0, 10.0),
    ("projectile_meteo_s2", 8.0, 8.0, 0.0, 10.0),
];

/// (character, timing) of its default attack's aftershocks.
pub(crate) const AFTERSHOCKS: &[(&str, AftershockTiming)] = &[
    ("char_1027_greyy2", AtStop(0.15)),
    ("char_1035_wisdel", AtStop(0.15)),
    ("char_391_rosmon", Apart(0.15)),
];
