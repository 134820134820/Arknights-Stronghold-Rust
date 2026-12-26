use crate::spell_field::{cast, enemy, field, healing_times, step};
use crate::support;
use serde_json::json;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_skips_recovering_target() {
    for burst in [false, true] {
        let mut b = field("char_245_cello", 0);
        if burst {
            let mut d = DamageEvent::new(Some(0), DamageType::Element, 2000.);
            d.element = Some("apoptosis");
            let j = b
                .actors()
                .iter()
                .position(|a| a.is_enemy() && a.alive)
                .unwrap();
            b.deal_damage(j, d);
        }
        step(&mut b, 20);
        assert_eq!(b.actors()[0].active, !burst);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumen_and_chestnut_wait_for_the_selected_healing_animation() {
    assert_eq!(healing_times("chess_char_4_06_a", 2, false), [13, 100]);
    assert_eq!(healing_times("chess_char_1_15_a", 1, false), [26, 113]);
    let lumen = healing_times("chess_char_4_06_a", 2, true);
    let chestnut = healing_times("chess_char_1_15_a", 1, true);
    assert_eq!((lumen, chestnut), (vec![12, 85], vec![20, 66, 112]));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn eyja_repeats_heals_at_the_multi_heal_interval() {
    let unit = "chess_char_5_01_a";
    assert_eq!(healing_times(unit, 2, false), [13, 100]);
    let heals = healing_times(unit, 2, true);
    assert_eq!(&heals[..5], &[9, 15, 21, 27, 33]);
    assert_eq!(heals[5], 96);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn multi_heal_can_pick_an_ally_injured_after_the_first_pulse() {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid":1,"kind":"chess","chessId":"chess_char_5_01_a","skillIndex":2,"row":9,"col":3,"dir":"RIGHT","items":[],"potential":6},
        {"uid":2,"kind":"chess","chessId":"chess_char_1_20_a","skillIndex":1,"row":9,"col":2,"dir":"RIGHT","items":[],"potential":6}
    ]);
    spec["spawns"] =
        json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"interval":0.1,"routeIndex":0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime":{"stats":{"maxHp":10_000_000,"atk":0,"moveSpeed":0.01}}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 14);
    cast(&mut b);
    step(&mut b, 55);
    b.lose_hp(0, b.actors()[0].max_hp() * 0.9, None, &[]);
    step(&mut b, 11);
    b.lose_hp(1, b.actors()[1].max_hp() * 0.2, None, &[]);
    let before = b.actors()[1].hp();
    step(&mut b, 6);
    assert!(b.actors()[1].hp() > before);
    let hp = b.actors()[0].hp();
    assert!(b.status(enemy(&b), 0, simcore_model::combat::Status::Stun, 1.));
    step(&mut b, 18);
    assert_eq!(b.actors()[0].hp(), hp);
}
