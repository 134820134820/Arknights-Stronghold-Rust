//! Playback of an ability clip, shared by operator and enemy casts.

/// The playback scale of an ability's clip. The clip of `clip` seconds plays over the ability's time,
/// `time` seconds or (None) the owner's attack `interval`, at max(time / clip, 0.1), capped by `max_scale`
/// (None: no cap). Under a slowdown of factor `slow` (1: none) the cap becomes min(cap / slow, 2.5) for a
/// clip that follows the attack interval, and a clip on its own time plays `slow` times slower. The clip's
/// events, the hit among them, move with the scale.
///
/// Enemy casts use the same rule (`Cast::scale`); keep the two on this function.
pub fn playback_scale(
    clip: f64,
    time: Option<f64>,
    max_scale: Option<f64>,
    interval: f64,
    slow: f64,
) -> f64 {
    let slowed = (slow - 1.).abs() > 1e-9;
    match time {
        None => {
            let scale = (interval / clip).max(0.1);
            let cap = max_scale.map(|cap| if slowed { (cap / slow).min(2.5) } else { cap });
            cap.map_or(scale, |cap| scale.min(cap))
        }
        Some(time) => {
            let scale = (time / clip).max(0.1);
            max_scale.map_or(scale, |cap| scale.min(cap)) / slow
        }
    }
}

#[cfg(test)]
mod tests {
    use super::playback_scale;

    #[test]
    fn attack_speed_clips_follow_the_interval_up_to_the_cap() {
        // skchr_turdus_2: a 1.5 s clip with a scale cap of 1
        assert_eq!(playback_scale(1.5, None, Some(1.), 2.85, 1.), 1.);
        assert!((playback_scale(1.5, None, Some(1.), 0.9, 1.) - 0.6).abs() < 1e-12);
        assert_eq!(playback_scale(1.5, None, None, 0.1, 1.), 0.1);
    }

    #[test]
    fn a_clip_on_its_own_time_plays_at_one_unless_slowed() {
        assert_eq!(playback_scale(2.0, Some(2.0), Some(1.), 1.0, 1.), 1.);
        assert_eq!(playback_scale(2.0, Some(2.0), None, 1.0, 2.), 0.5);
    }
}
