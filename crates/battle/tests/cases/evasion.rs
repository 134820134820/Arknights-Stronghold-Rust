use crate::attack_field::{exit, op, scenario};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{Buff, DamageCancellation};
use simcore_model::combat::DamageType;

fn evasive(key: &str) -> Buff {
    let mut buff = Buff::new("test:evade", json!({(key): 1.}));
    buff.persist = true;
    buff
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_successful_cancellation_notifies_dodge_listeners() {
    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1007_slime", 9, 1);
    let i = enemies(&b)[0];
    b.actor_mut(i).put(evasive("dodgeArts"));
    #[derive(Debug, Default)]
    struct Dodges(usize);
    b.content_mut().insert(Dodges::default());
    b.hooks_mut().on_dodge.on(0, false, |b, _, _| {
        b.content_mut().get_or_default::<Dodges>().0 += 1;
    });
    let hit = crate::support::ordinary_damage(Some(0), DamageType::Arts, 100.);
    let mut protected = hit.clone();
    protected.ignored_cancellations = &[DamageCancellation::Dodge];
    assert!(b.deal_damage(i, protected) > 0.);
    assert_eq!(b.content().get::<Dodges>().unwrap().0, 0);
    assert_eq!(b.deal_damage(i, hit), 0.);
    assert_eq!(b.content().get::<Dodges>().unwrap().0, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rejected_dodge_preserves_flametails_single_use_evade() {
    use crate::operator_field::{advance, cast, enemy, field};
    let mut b = field("chess_char_5_24_b", 0, 1);
    let e = enemy(&b);
    b.reposition_enemy(e, (12., 9.));
    cast(&mut b);
    advance(&mut b, 2);
    // Her passive aura can evade the next hit before S1 sees it.
    b.actor_mut(0).remove("flamtl:dodge");
    assert!(b.actors()[0].buff("flamtl:evade").is_some());
    let hit = crate::support::ordinary_damage(Some(e), DamageType::Phys, 100.);
    let mut protected = hit.clone();
    protected.ignored_cancellations = &[DamageCancellation::Dodge];
    assert!(b.deal_damage(0, protected) > 0.);
    assert!(b.actors()[0].buff("flamtl:evade").is_some());
    assert_eq!(b.deal_damage(0, hit), 0.);
    assert!(b.actors()[0].buff("flamtl:evade").is_none());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemys_death_burst_is_evaded() {
    let lost = |evades: bool| {
        let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1203_sfhu", 9, 1);
        if evades {
            b.actor_mut(0).put(evasive("dodgeArts"));
        }
        let i = enemies(&b)[0];
        b.actor_mut(i).put(Buff::new("test:atk", json!({"atkFlat": 500.})));
        b.reposition_enemy(i, (5., 9.));
        let before = b.actors()[0].hp();
        exit(&mut b, i, true);
        before - b.actors()[0].hp()
    };
    assert!(lost(false) > 0.);
    assert_eq!(lost(true), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_reflection_is_evaded() {
    let lost = |evades: bool| {
        let mut b = scenario(vec![op("char_136_hsguma", 1, 4)], "enemy_1007_slime", 9, 1);
        let i = enemies(&b)[0];
        if evades {
            b.actor_mut(i).put(evasive("dodgePhys"));
        }
        let before = b.actors()[i].hp();
        b.deal_damage(0, crate::support::ordinary_damage(Some(i), DamageType::Phys, 1000.));
        before - b.actors()[i].hp()
    };
    assert!(lost(false) > 0.);
    assert_eq!(lost(true), 0.);
}
