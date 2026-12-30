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
    let clip = clip as f32;
    let slow = slow as f32;
    let max_scale = max_scale.map(|cap| cap as f32);
    let scale = match time {
        None => {
            let scale = (interval as f32 / clip).max(0.1);
            let cap = max_scale.map(|cap| if slow != 1. { (cap / slow).min(2.5) } else { cap });
            cap.map_or(scale, |cap| scale.min(cap))
        }
        Some(time) => {
            let scale = (time as f32 / clip).max(0.1);
            max_scale.map_or(scale, |cap| scale.min(cap)) / slow
        }
    };
    f64::from(scale)
}

#[cfg(test)]
mod tests {
    use super::playback_scale;

    #[test]
    fn kazemaru_passes_the_attack_event_on_the_ninth_leader_tick() {
        use crate::wave_content::{Frame, attack_timing_record};
        let attack = attack_timing_record(&serde_json::json!({
            "T": 1.3, "event": 0.433333, "s": 1., "mas": -1., "wait": 1
        }))
        .unwrap();
        assert_eq!(attack.strike_ticks(Frame::LEADER, 1.2, 1.), 9);
    }

    #[test]
    fn attack_speed_clips_follow_the_interval_up_to_the_cap() {
        // skchr_turdus_2: a 1.5 s clip with a scale cap of 1
        assert_eq!(playback_scale(1.5, None, Some(1.), 2.85, 1.), 1.);
        assert_eq!(playback_scale(1.5, None, Some(1.), 0.9, 1.), f64::from(0.9_f32 / 1.5));
        assert_eq!(playback_scale(1.5, None, None, 0.1, 1.), f64::from(0.1_f32));
    }

    #[test]
    fn a_clip_on_its_own_time_plays_at_one_unless_slowed() {
        assert_eq!(playback_scale(2.0, Some(2.0), Some(1.), 1.0, 1.), 1.);
        assert_eq!(playback_scale(2.0, Some(2.0), None, 1.0, 2.), 0.5);
    }
}
