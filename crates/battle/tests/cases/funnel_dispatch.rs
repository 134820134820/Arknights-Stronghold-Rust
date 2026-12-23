//! Idle funnels dispatch on their owner's shot. A launched funnel can keep chasing.
use super::attack_timing::{ReleaseFrames, release_frames, trace_release};
use crate::attack_field::{cast, exit, field, op, step};
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::combat::Status;

#[derive(Debug, Default)]
struct DroneHits(usize);

fn watch(b: &mut Battle) {
    b.actor_mut(0).content_mut().insert(DroneHits::default());
    b.hooks_mut().on_damage_hit.on(0, false, |b, _, d| {
        if d.source == Some(0)
            && d.tags
                .iter()
                .any(|tag| matches!(*tag, "gdglow:drone" | "gdglow:blast" | "kjera:drone"))
        {
            b.actor_mut(0).content_mut().get_or_default::<DroneHits>().0 += 1;
        }
    });
}

fn drone_hits(b: &Battle) -> usize {
    b.actors()[0].content().get::<DroneHits>().unwrap().0
}

fn dispatch_after_idle(id: &str, skill: usize) {
    let mut b = field(vec![op(id, skill, 6)], 14, 2);
    cast(&mut b);
    step(&mut b, 50);
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j)
        .collect();
    assert_eq!(enemies.len(), 2);
    trace_release(&mut b);
    watch(&mut b);
    for (wave, j) in enemies.into_iter().enumerate() {
        assert!(b.actors()[0].active);
        b.actor_mut(0)
            .content_mut()
            .insert(ReleaseFrames::default());
        b.actor_mut(0).content_mut().insert(DroneHits::default());
        b.reposition_enemy(j, (8., 9.));
        for _ in 0..80 {
            step(&mut b, 1);
            if release_frames(&b).release.is_some() {
                break;
            }
            assert_eq!(drone_hits(&b), 0, "{id} skill={skill} wave={wave}");
        }
        let f = release_frames(&b);
        assert!(f.release.unwrap() > f.start.unwrap());
        step(&mut b, 1);
        assert_eq!(drone_hits(&b), 2, "{id} wave={wave}");
        if wave == 0 {
            exit(&mut b, j, true);
            step(&mut b, 80);
        } else {
            // Already dispatched drones can keep firing outside the owner's range.
            b.reposition_enemy(j, (14., 9.));
            step(&mut b, 60);
            assert!(drone_hits(&b) > 2);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kjera_dispatch_after_idle() {
    dispatch_after_idle("chess_char_3_08_b", 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goldenglow_dispatch_after_idle_s1() {
    dispatch_after_idle("char_377_gdglow", 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goldenglow_dispatch_after_idle_s2() {
    dispatch_after_idle("char_377_gdglow", 1);
}

fn dispatch_under_control(id: &str, skill: usize) {
    for status in [
        Status::Stun,
        Status::Freeze,
        Status::Levitate,
        Status::Sleep,
        Status::Disarm,
    ] {
        let mut b = field(vec![op(id, skill, 6)], 14, 1);
        cast(&mut b);
        step(&mut b, 50);
        let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        trace_release(&mut b);
        watch(&mut b);
        b.actor_mut(0).set_attack_timing(0.3, None);
        assert!(
            b.apply_status(None, 0, StatusEvent::new(status, 3.)),
            "{status:?}"
        );
        b.reposition_enemy(j, (8., 9.));
        step(&mut b, 5);
        assert_eq!(drone_hits(&b), 0, "owner still on cooldown: {status:?}");
        step(&mut b, 8);
        assert!(b.actors()[0].active);
        assert!(release_frames(&b).start.is_none());
        assert_eq!(drone_hits(&b), 2, "ready under {status:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kjera_idle_funnels_dispatch_while_stunned() {
    dispatch_under_control("chess_char_3_08_b", 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goldenglow_s1_idle_funnels_dispatch_while_stunned() {
    dispatch_under_control("char_377_gdglow", 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goldenglow_s2_idle_funnels_dispatch_while_stunned() {
    dispatch_under_control("char_377_gdglow", 1);
}
