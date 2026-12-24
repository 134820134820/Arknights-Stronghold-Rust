// Some projectiles vanish when the unit that fired them falls; any other one lands.
use crate::spell_field::{cast, setup, step};
use crate::support;

use serde_json::json;
use simcore_engine::engine::Battle;

#[derive(Debug, Default)]
struct Hits(Vec<(u32, bool, Vec<&'static str>)>);

/// Frames of the operator's skill hits (those tagged `tag`, or all) after its cast, and the operator knocked out `fall` frames after the cast.
fn skill_hits(unit: &str, skill: usize, tag: Option<&'static str>, fall: Option<u32>) -> Vec<u32> {
    let mut b: Battle = setup(
        support::pack(),
        Some((unit, skill)),
        &["enemy_1007_slime"],
        5,
        |_| {},
    );
    step(&mut b, 14);
    cast(&mut b);
    let start = b.tick;
    b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
        if d.source == Some(0) {
            let hit = (b.tick, d.is_skill, d.tags.to_vec());
            b.content_mut().get_or_default::<Hits>().0.push(hit);
        }
    });
    for frame in 0..240 {
        if fall == Some(frame) {
            b.knock_out(0);
        }
        step(&mut b, 1);
    }
    let hits = std::mem::take(&mut b.content_mut().get_or_default::<Hits>().0);
    let mut frames: Vec<u32> = hits
        .into_iter()
        .filter(|(_, skill, tags)| tag.map_or(*skill, |tag| tags.contains(&tag)))
        .map(|(tick, ..)| tick - start)
        .collect();
    frames.dedup();
    frames
}

// (operator, skill, how many of its hits come before it falls). Nymph's bolt is in the air; Saileach's flag too;
// Typhon has shot the first arrow of a volley, Clemence the first of three shells.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn projectiles_bound_to_their_source_vanish_with_it() {
    for (unit, skill, tag, landed) in [
        ("chess_char_6_10_a", 1, None, 0),
        ("char_479_sleach", 2, Some("sleach:strike"), 0),
        ("char_2012_typhon", 2, None, 1),
        ("chess_char_6_04_a", 2, Some("clemnt:bomb"), 1),
        ("chess_char_2_07_a", 1, Some("liesel:cast"), 0),
    ] {
        let hits = skill_hits(unit, skill, tag, None);
        eprintln!("{unit} {hits:?}");
        assert!(hits.len() > landed, "{unit}: {hits:?}");
        let fall = if landed == 0 {
            hits[0] - 1
        } else {
            hits[landed - 1] + 1
        };
        let left = skill_hits(unit, skill, tag, Some(fall));
        assert_eq!(left, hits[..landed], "{unit}: whole {hits:?}");
    }
}

// Neighbour: a skill bolt of the other kind reaches its target all the same.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn other_projectiles_land_after_their_source_fell() {
    let (unit, skill, tag) = ("chess_char_5_23_a", 1, None);
    let hits = skill_hits(unit, skill, tag, None);
    eprintln!("{unit} {hits:?}");
    assert_eq!(skill_hits(unit, skill, tag, Some(hits[0] - 1))[0], hits[0]);
}

/// What Lumen's healing rain gives the ally beside him in the three seconds after it starts to fall.
fn rain_healed(lumen_falls: bool) -> f64 {
    let mut spec = crate::base_spec();
    let unit = |uid, chess, col| {
        json!({"uid": uid, "kind": "chess", "chessId": chess, "row": 10, "col": col, "dir": "RIGHT",
            "items": [], "skillIndex": 0, "potential": 6})
    };
    spec["players"][0]["units"] = json!([
        unit(1, "chess_char_4_06_a", 3),
        unit(2, "chess_char_1_10_a", 4)
    ]);
    let data = crate::resolve(&spec);
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 14);
    let ally = 1;
    b.lose_hp(ally, 900., None, &[]);
    cast(&mut b);
    for _ in 0..90 {
        if b.actors()[ally]
            .buffs()
            .iter()
            .any(|f| f.key == "lumen:rain:1")
        {
            break;
        }
        step(&mut b, 1);
    }
    assert!(
        b.actors()[ally]
            .buffs()
            .iter()
            .any(|f| f.key == "lumen:rain:1")
    );
    if lumen_falls {
        b.knock_out(0);
    }
    let hp = b.actors()[ally].hp();
    step(&mut b, 90);
    b.actors()[ally].hp() - hp
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumens_rain_stops_with_him() {
    assert_eq!(rain_healed(true), 0.);
    assert!(rain_healed(false) > 0.);
}
