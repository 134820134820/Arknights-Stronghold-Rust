use crate::attack_field::{board_spec, build_board, defender, step};

// 访问团持盾者 hardens: +10% DEF and +5 resistance every 3 s, ten layers at most.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_shield_bearer_hardens_every_three_seconds_up_to_ten_layers() {
    let key = "enemy_1387_winshd";
    let mut b = build_board(board_spec(vec![defender(4)], key, 10, 1));
    b.actor_mut(0).set_no_attack(true);
    let i = loop {
        step(&mut b, 1);
        if let Some(i) = b.actors().iter().position(|a| a.key() == key) {
            break i;
        }
    };
    assert_eq!(b.actors()[i].defenses(), (1200., 20.));
    step(&mut b, 85);
    assert_eq!(b.actors()[i].defenses(), (1200., 20.));
    step(&mut b, 10);
    assert_eq!(b.actors()[i].defenses(), (1320., 25.));
    step(&mut b, 90);
    assert_eq!(b.actors()[i].defenses(), (1440., 30.));
    step(&mut b, 90 * 8);
    assert_eq!(b.actors()[i].defenses(), (2400., 70.));
    step(&mut b, 90 * 2);
    assert_eq!(b.actors()[i].defenses(), (2400., 70.));
}
