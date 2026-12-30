//! How thrown objects move, and when the aftershocks of an attack land (table in projectile_flight_table.rs).

#[rustfmt::skip]
#[path = "projectile_flight_table.rs"]
mod table;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Tiles a second; 0 for one that appears on its target.
    pub speed: f64,
    /// Tiles a second towards every target after the first.
    pub rebound: f64,
    /// Seconds from reaching the target to the stop, unless the ability's blackboard gives its own.
    pub stay: f64,
    /// Seconds it exists at most.
    pub life: f64,
    /// Seconds from the launch to the hit of one that does not travel.
    pub wait: f64,
}

/// When the aftershocks of an attack land after its main hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AftershockTiming {
    /// All together, when the attack's projectile stops this many seconds after reaching its target.
    AtStop(f64),
    /// One by one: each a shot of its own, this many seconds (at the clip's playback scale) after the one before.
    Apart(f64),
}

/// The flight of projectile `key`. The keys are written in the kits, so an unknown one is a mistake there.
pub fn flight(key: &str) -> Flight {
    find(key).unwrap_or_else(|| panic!("no flight for projectile {key}"))
}

/// Flight parameters by projectile ID.
pub fn find(key: &str) -> Option<Flight> {
    let row = table::FLIGHTS
        .binary_search_by(|row| row.0.cmp(key))
        .ok()
        .or_else(|| table::FLIGHTS.iter().position(|row| row.0.eq_ignore_ascii_case(key)))?;
    let (_, speed, rebound, stay, life, wait) = table::FLIGHTS[row];
    Some(Flight { speed, rebound, stay, life, wait })
}

/// The aftershocks of `char_id`'s default attack.
pub fn aftershocks(char_id: &str) -> Option<AftershockTiming> {
    table::AFTERSHOCKS.iter().find(|e| e.0 == char_id).map(|e| e.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_projectile_is_found_by_its_key() {
        for row in table::FLIGHTS {
            assert_eq!(flight(row.0).speed, row.1);
        }
        let bow = flight("projectile_chr_archet_s2");
        assert_eq!((bow.speed, bow.rebound), (10., 6.));
    }

    #[test]
    fn rosmontis_fires_her_aftershocks_and_greyy_leaves_them_in_the_bolt() {
        assert_eq!(aftershocks("char_391_rosmon"), Some(AftershockTiming::Apart(0.15)));
        assert_eq!(aftershocks("char_1027_greyy2"), Some(AftershockTiming::AtStop(0.15)));
        assert_eq!(flight("projectile_enemy_dthrow").stay, 4.);
        assert_eq!(aftershocks("char_219_meteo"), None);
    }
}
