//! How a heal reaches its target (table in heal_flight_table.rs).
//!
//! An instant heal lands on the attack event. A ranged heal only launches its projectile then and heals
//! when the projectile arrives. A homing projectile chases the target at its speed in tiles a second and
//! arrives on the frame the rest of the way is within one frame's step; a lobbed one covers the
//! horizontal distance at its speed.

#[rustfmt::skip]
#[path = "heal_flight_table.rs"]
mod table;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HealFlight {
    /// The heal lands as the attack strikes.
    Instant,
    /// A projectile at this many tiles a second.
    Projectile(f64),
}

impl HealFlight {
    /// Seconds from the launch to the heal over `distance` tiles, in whole frames of `dt`.
    pub fn seconds(self, distance: f64, dt: f64) -> f64 {
        match self {
            Self::Instant => 0.,
            Self::Projectile(speed) => (distance / (speed * dt) - 1e-9).ceil().max(0.) * dt,
        }
    }
}

/// The heal ability `node` of `char_id`, named as in the pack's `attackWindup`.
pub fn node(char_id: &str, node: &str) -> Option<HealFlight> {
    table::NODES
        .iter()
        .find(|(c, n, _)| *c == char_id && *n == node)
        .map(|e| e.2)
}

/// The heal abilities of `char_id`.
pub fn nodes(char_id: &str) -> impl Iterator<Item = (&'static str, HealFlight)> + '_ {
    table::NODES
        .iter()
        .filter(move |e| e.0 == char_id)
        .map(|e| (e.1, e.2))
}

/// How the skill's own heal travels, when the skill is a heal.
pub fn skill(skill: &str) -> Option<HealFlight> {
    table::SKILLS.iter().find(|(s, _)| *s == skill).map(|e| e.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turdus_heals_fly_at_ten_tiles_a_second_and_shining_heals_at_once() {
        assert_eq!(
            node("char_4224_turdus", "Modes/Default/Body/Attack"),
            Some(HealFlight::Projectile(10.))
        );
        assert_eq!(skill("skchr_turdus_2"), Some(HealFlight::Projectile(10.)));
        assert_eq!(
            node("char_147_shining", "Modes/Default/Body/Attack"),
            Some(HealFlight::Instant)
        );
        // a lobbed projectile at 5 tiles a second
        assert_eq!(
            node("char_003_kalts", "Modes/Default/Body/Attack"),
            Some(HealFlight::Projectile(5.))
        );
    }

    #[test]
    fn a_flight_takes_whole_frames() {
        let dt = 1. / 30.;
        let f = HealFlight::Projectile(10.);
        assert!((f.seconds(1.0, dt) - 0.1).abs() < 1e-9);
        assert!((f.seconds(1.05, dt) - 4. * dt).abs() < 1e-9);
        assert_eq!(f.seconds(0., dt), 0.);
        assert_eq!(HealFlight::Instant.seconds(3., dt), 0.);
    }
}
