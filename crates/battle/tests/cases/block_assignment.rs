use crate::equipment_field::{setup, start};
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_blocker_refresh_ranks_the_whole_batch_without_stealing_an_existing_contact() {
    let mut spec = setup("chess_char_1_05_a", &[]);
    spec["spawns"][0]["count"] = json!(2);
    spec["spawns"][0]["interval"] = json!(0.);
    for (x, y, first_wins) in [(5.10, 5.55, true), (5.55, 5.10, false)] {
        let mut b = start(&spec);
        let enemies: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(i, a)| a.is_enemy().then_some(i))
            .collect();
        let (first, second) = (enemies[0], enemies[1]);
        b.reposition_enemy(first, (x, 10.));
        b.reposition_enemy(second, (y, 10.));
        assert!(b.actors()[first].blocker.is_none() && b.actors()[second].blocker.is_none());
        b.refresh_block_contacts(0);
        let (held, free) = if first_wins {
            (first, second)
        } else {
            (second, first)
        };
        assert_eq!(b.actors()[held].blocker, Some(0), "{x} vs {y}");
        assert_eq!(b.actors()[free].blocker, None);
        b.reposition_enemy(free, (5., 10.));
        b.refresh_block_contacts(0);
        assert_eq!(b.actors()[held].blocker, Some(0));
        assert_eq!(b.actors()[free].blocker, None);
    }
}
