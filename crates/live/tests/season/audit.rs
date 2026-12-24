//! Nothing the season has may lose an effect to work the core skips.
//!
//! The core runs an aura only when something it declared to depend on has moved. An operator, enemy, item, bond or
//! strategy whose aura depends on more would come out wrong without a word. Here all of them fight, in every mode, once
//! as usual and once audited (`Battle::audit`: nothing is skipped), and both must agree on every frame. The fights are
//! made from the season's own tables, so new content is in them without anyone adding it; what no fight brought onto the
//! field fails the test too.
use simcore::engine::Battle;
use super::{cover::{self, Fight, Names}, data, open};
use simcore_season::{Season, array};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Fight it out in both ways. Returns what stood on the field, and what went wrong.
fn compare(season: &Season, fight: &Fight) -> (Names, Option<String>) {
    let build = || Battle::prepare(&fight.spec, &season.pack).and_then(|b| b.build());
    let (mut plain, mut audited) = match (build(), build()) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return (Names::new(), Some(e)),
    };
    // Whatever the build starts them with.
    plain.audit(false);
    audited.audit(true);
    let mut units = BTreeMap::new();
    for unit in array(&fight.spec["players"]).iter().flat_map(|p| array(&p["units"])) {
        units.insert(unit["uid"].to_string(), cover::unit_names(unit));
    }
    let mut stood = Names::new();
    let mut wrong = None;
    while plain.result().is_none() && plain.tick() < fight.cap {
        if let Err(e) = plain.step().and_then(|_| audited.step()) {
            wrong = Some(e);
            break;
        }
        let (usual, checked) = (plain.units(), audited.units());
        if usual != checked {
            let unit = usual.iter().zip(&checked).find(|(a, b)| a != b);
            wrong = Some(format!("tick {}: usual and audited differ, first in {unit:?}", plain.tick()));
            break;
        }
        if plain.tick() % 5 == 1 {
            for unit in usual {
                if unit.enemy {
                    stood.insert(cover::name("enemy", &unit.key.into()));
                } else if let Some(names) = units.remove(&unit.uid.to_string()) {
                    stood.extend(names);
                }
            }
        }
    }
    if wrong.is_none() && plain.result() != audited.result() {
        wrong = Some("usual and audited end differently".into());
    }
    (stood, wrong)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn everything_in_the_season_fights_the_same_when_nothing_is_skipped() {
    let season = open();
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let (fights, wanted) = cover::fights(&season, &data(), jobs, 0).unwrap();
    let next = AtomicUsize::new(0);
    let done: Vec<_> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..jobs)
            .map(|_| {
                s.spawn(|| {
                    let mut out = vec![];
                    while let Some(fight) = fights.get(next.fetch_add(1, Ordering::Relaxed)) {
                        out.push((fight, compare(&season, fight)));
                    }
                    out
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    let (mut stood, mut wrong) = (Names::new(), BTreeMap::<String, Vec<String>>::new());
    for (fight, (names, error)) in done {
        // Bonds and strategies are on the field with the player.
        stood.extend(names);
        stood.extend(cover::content(&fight.spec).into_iter().filter(|n| n.starts_with("bond ") || n.starts_with("strategy ")));
        if let Some(error) = error {
            let who: Vec<String> = cover::content(&fight.spec).into_iter().collect();
            wrong.entry(error).or_default().push(format!("{} {}: {}", fight.class, fight.spec["fieldId"], who.join(", ")));
        }
    }
    let report: Vec<String> =
        wrong.iter().map(|(error, at)| format!("{error}\n    in {} fights, such as {}", at.len(), at[0])).collect();
    assert!(report.is_empty(), "{} fights went wrong:\n{}", report.len(), report.join("\n"));
    let missing: Vec<&String> = wanted.difference(&stood).collect();
    assert!(missing.is_empty(), "no fight brought these onto the field, so nothing checked them: {missing:#?}");
}
