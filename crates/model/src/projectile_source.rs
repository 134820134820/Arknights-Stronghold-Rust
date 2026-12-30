//! Projectiles that vanish with the unit that fired them: such a projectile stops, without its effects, on the
//! first frame its source is gone. A generated table.

/// Projectile keys, sorted.
pub const STOPS_WITH_SOURCE: [&str; 16] = [
    "projectile_chr_angel2_s3_start",
    "projectile_chr_clemnt_s3",
    "projectile_chr_glady_s1",
    "projectile_chr_glady_s2",
    "projectile_chr_gvial2_s2",
    "projectile_chr_kalts2_s3_2",
    "projectile_chr_liesel_s2_1",
    "projectile_chr_liesel_s2_2",
    "projectile_chr_liesel_s2_3",
    "projectile_chr_nymph_s2",
    "projectile_chr_pasngr_s3",
    "projectile_chr_poca_s3",
    "projectile_chr_typhon_s3",
    "projectile_chr_wisdel_token",
    "projectile_enemy_sgrobh_1",
    "projectile_enemy_sgrobh_2",
];

/// (skill id, the projectile of the skill's own ability) where that projectile is one of them, sorted.
pub const SKILL_PROJECTILES: [(&str, &str); 8] = [
    ("skchr_glady_1", "projectile_chr_glady_s1"),
    ("skchr_liesel_2", "projectile_chr_liesel_s2_1"),
    ("skchr_necras_2", "projectile_chr_necras_s2"),
    ("skchr_nymph_2", "projectile_chr_nymph_s2"),
    ("skchr_pasngr_3", "projectile_chr_pasngr_s3"),
    ("skchr_poca_3", "projectile_chr_poca_s3"),
    ("skchr_ulpia_1", "projectile_chr_ulpia_s1"),
    ("sktok_wisdel_wward", "projectile_chr_wisdel_token"),
];

/// Whether projectile `key` vanishes once its source is gone.
pub fn stops_with_source(key: &str) -> bool {
    STOPS_WITH_SOURCE.binary_search(&key).is_ok()
}

/// Whether the projectile that skill `id` fires in the attack's place vanishes once its source is gone.
pub fn skill_stops_with_source(id: &str) -> bool {
    SKILL_PROJECTILES.binary_search_by(|(skill, _)| (*skill).cmp(id)).is_ok()
}
