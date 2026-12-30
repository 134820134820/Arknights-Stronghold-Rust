// Collider radii in map tiles.
pub const ALLY: f64 = 0.25;
pub const ENEMY: f64 = 0.1;

pub fn enemy_radius(key: &str) -> f64 {
    match key {
        "enemy_1428_lrsoul" | "trap_039_dstnta" => 0.25,
        _ => ENEMY,
    }
}

pub fn enemy_box(key: &str) -> Option<[f64; 4]> {
    match key {
        "enemy_1521_dslily" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_2123_dyjsww" => Some([2.95, 2.95, 0.0, 0.0]),
        "enemy_9013_acstmk" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9013_acstmk_2" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9021_acduml" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9021_acduml_2" => Some([4.95, 2.95, 1.0, 1.0]),
        "enemy_9027_acfnca" => Some([1.0, 2.95, 0.0, 0.0]),
        "enemy_9029_acfnc" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9029_acfnc_2" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9032_aclionk" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9033_acdeer" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9035_acspider" => Some([4.95, 2.95, 0.0, 1.0]),
        "enemy_9035_acspider_2" => Some([4.95, 2.95, 0.0, 1.0]),
        _ => None,
    }
}
