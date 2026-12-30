use crate::attack_field::{field, op};
use crate::summon_field::enemies;
use simcore_model::combat::DamageType;

#[derive(Debug, Default)]
struct Applied(Vec<bool>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nothing_hits_again_between_a_lethal_hit_and_the_departure() {
    let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 9, 1);
    let i = enemies(&b)[0];
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        let follow = d.tags.contains(&"follow");
        b.content_mut().get_or_default::<Applied>().0.push(follow);
        if !follow {
            let mut next = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
            next.tags.push("follow");
            b.deal_damage(j, next);
        }
    });
    let hp = b.actors()[i].hp();
    b.deal_damage(i, crate::support::ordinary_damage(Some(0), DamageType::True, 1.));
    assert_eq!(b.content().get::<Applied>().unwrap().0, [false, true]);
    b.deal_damage(i, crate::support::ordinary_damage(Some(0), DamageType::True, hp));
    assert_eq!(b.content().get::<Applied>().unwrap().0, [false, true, false]);
    assert!(!b.actors()[i].is_alive());
}
