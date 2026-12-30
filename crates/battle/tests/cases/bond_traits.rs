use crate::support;
use crate::trait_field::{advance, unit};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DeathReason, StatusEvent};
use simcore_model::combat::{DamageType, Status};

const SHARK: &str = "chess_char_1_03_a"; // 幽灵鲨: MELEE, egirShip + indomShip

fn spec(units: Value, bonds: Value) -> Value {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = bonds;
    spec["timeLimit"] = json!(1000);
    spec["flags"] = json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":true});
    spec["routes"] = json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"def":0,"maxHp":1e9,"moveSpeed":0.01}}});
    spec
}

/// The field once every piece has landed and the slime stands on it.
fn field(units: Value, bonds: Value) -> Battle {
    let count = units.as_array().unwrap().len();
    let spec = spec(units, bonds);
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while !(0..count).all(|i| b.actors()[i].deployment() > 0) || slime(&b).is_none() {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    b
}

fn slime(b: &Battle) -> Option<usize> {
    b.actors().iter().position(|a| a.key() == "enemy_1007_slime" && a.alive)
}

fn bond(id: &str, count: u32, layers: u32) -> Value {
    json!({(id): {"active": true, "tier": 2, "count": count, "layers": layers}})
}

fn layers(b: &Battle, bond: &str) -> f64 {
    b.field_effects(0).layers.live(bond)
}

fn has(b: &Battle, unit: usize, key: &str) -> bool {
    b.actors()[unit].buffs().iter().any(|buff| buff.key.starts_with(key))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_a_lethania_member_summons_as_it_falls() {
    let units = json!([unit(1, "chess_char_2_07_a", 10, 5, 0), unit(2, SHARK, 10, 7, 0)]);
    let mut b = field(units, bond("lethaniaShip", 6, 10));
    let summons = |b: &Battle| b.actors().iter().filter(|a| a.is_summon()).count();
    b.knock_out(1);
    assert_eq!(summons(&b), 0);
    b.knock_out(0);
    assert_eq!(summons(&b), 1);
}

/// What the slime loses to the summons of five fallen members in ten seconds, and whether a chorus was among them.
fn summons_hurt(motion: &str) -> (f64, bool) {
    let units: Vec<_> = (0..5).map(|i| unit(1 + i, "chess_char_2_07_a", 10, 4 + i as i64, 0)).collect();
    let mut spec = spec(json!(units), bond("lethaniaShip", 6, 999));
    spec["routes"][0]["motion"] = json!(motion);
    let mut data = crate::resolve(&spec);
    data["wave"]["enemy_1007_slime"]["motion"] = json!(motion);
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    advance(&mut b, 2.);
    for i in 0..5 {
        b.knock_out(i);
    }
    let chorus = b.actors().iter().any(|a| a.is_summon() && a.key().contains("enemy_9026_acltm"));
    let foe = slime(&b).unwrap();
    let hp = b.actors()[foe].hp();
    advance(&mut b, 10.);
    (hp - b.actors()[foe].hp(), chorus)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn both_lethania_summons_leave_fliers_alone() {
    let (hurt, chorus) = summons_hurt("WALK");
    assert!(hurt > 0. && chorus, "{hurt} {chorus}");
    assert_eq!(summons_hurt("FLY"), (0., true));
}

// 攻速和元素损伤回复速度的变化取决于层数。
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn abyssal_garrisons_read_the_layers_of_an_inactive_bond() {
    let bonds = json!({"egirShip": {"active": false, "tier": 0, "count": 1, "layers": 40}});
    let mut b = field(json!([unit(1, "chess_char_4_11_a", 10, 5, 0)]), bonds.clone());
    let enemy = slime(&b).unwrap();
    b.deal_damage(enemy, crate::support::sourceless_damage(DamageType::True, 1., Some(0), None));
    assert!(!has(&b, enemy, "gar:garrison_59_a:slow"));
    // A hit that deals nothing slows as well.
    b.deal_damage(enemy, crate::support::ordinary_damage(Some(0), DamageType::True, 0.));
    assert!(has(&b, enemy, "gar:garrison_59_a:slow"));

    let mut b = field(json!([unit(1, "chess_char_6_04_a", 10, 5, 0)]), bonds);
    let enemy = slime(&b).unwrap();
    let mut burst = Buff::new("erosionBurst", json!({}));
    burst.left = 10.;
    b.actor_mut(enemy).put(burst);
    let left = |b: &Battle| b.actors()[enemy].buffs().iter().find(|x| x.key == "erosionBurst").unwrap().left;
    let before = left(&b);
    advance(&mut b, 1.);
    assert!((before - left(&b) - 1.02).abs() < 1e-3, "{}", before - left(&b));
}

const AMIYA: &str = "chess_char_5_26_b"; // 身前一格每次叠层额外增加两层。

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_extra_layer_follows_the_piece_that_gains() {
    let units = json!([unit(1, "chess_char_3_23_a", 10, 6, 0), unit(2, AMIYA, 10, 5, 0)]);
    let mut b = field(units, bond("indomShip", 1, 0));
    b.knock_out(0);
    assert_eq!(layers(&b, "indomShip"), 4.);

    // 阿戈尔吞噬时，层数归被吞下的棋子。
    let mut behind = unit(3, AMIYA, 9, 6, 0);
    behind["dir"] = json!("UP");
    let units = |rest: Vec<Value>| {
        json!([vec![unit(1, SHARK, 10, 5, 0), unit(2, "chess_char_1_06_a", 10, 6, 0)], rest].concat())
    };
    let eaten = |rest| layers(&field(units(rest), bond("egirShip", 3, 0)), "egirShip");
    assert_eq!(eaten(vec![behind]), eaten(vec![]) + 2.);

    // 烈夏开局的临时层。
    let units = json!([unit(1, "chess_char_1_16_b", 10, 6, 0), unit(2, AMIYA, 10, 5, 0)]);
    let b = field(units, bond("ursusShip", 3, 0));
    assert_eq!(b.field_effects(0).layers.temp("ursusShip"), 10.);
}

// 此次叠层归上场的棋子。
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_second_grant_of_a_hand_switch_belongs_to_the_arrival() {
    let units = json!([unit(1, "chess_char_6_05_a", 10, 6, 0), unit(2, AMIYA, 10, 5, 0)]);
    let mut spec = spec(units, bond("raidShip", 3, 0));
    let player = &mut spec["players"][0];
    player["bonds"]["kazimierzShip"] = json!({"active": true, "tier": 1, "count": 3, "layers": 0});
    player["bench"] = json!([{"uid":9,"kind":"chess","chessId":"chess_char_3_20_a","items":[],"idx":0,
        "bonds":["kazimierzShip"],"commandLayerCapBonus":-3}]);
    player["contentInfo"] =
        json!({"handPieces":[{"slot":0,"id":"chess_char_3_20_a","bonds":["kazimierzShip"],"position":"MELEE"}]});
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while slime(&b).is_none() || b.actors()[0].is_entering() {
        support::step(&mut b).unwrap();
    }
    // 倒地：两个盟约各 6 + 2。
    b.knock_out(0);
    let joined = b.actors().iter().position(|a| a.alive && *a.uid() == json!(9));
    assert!(joined.is_some());
    assert_eq!(layers(&b, "raidShip"), 8.);
    assert_eq!(layers(&b, "kazimierzShip"), 14.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_opening_aura_reaches_only_the_pieces_already_down() {
    for (id, aura) in [("chess_char_3_10_a", "gar:garrison_142_a"), ("chess_char_5_10_a", "gar:garrison_144_a")] {
        let plain = "chess_char_1_06_a";
        let mut carrier = unit(2, id, 10, 5, 0);
        carrier["dir"] = json!("UP");
        let units = json!([unit(1, plain, 10, 4, 0), carrier, unit(3, plain, 10, 6, 0)]);
        let mut spec = spec(units, bond("egirShip", 3, 200));
        spec["flags"]["leadIn"] = json!(1);
        let mut data = crate::resolve(&spec);
        data["cells"] = json!(vec![87; 19 * 21]);
        let mut b = support::build(&spec, &data).unwrap();
        advance(&mut b, 1.5);
        assert_eq!([0, 1, 2].map(|i| has(&b, i, aura)), [true, true, false], "{id}");
    }
}

// 从最晚部署的成员开始，在自身和四邻寻找可通行的格子。
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_snow_giant_rises_beside_a_member_or_not_at_all() {
    let rises = |blocked: &[(i32, i32)]| {
        let units = json!([unit(1, "chess_char_1_06_a", 10, 1, 0), unit(2, "chess_char_1_06_a", 10, 6, 0)]);
        let mut spec = spec(units, bond("kjeragShip", 6, 10));
        spec["spawns"][0]["time"] = json!(60);
        spec["players"][0]["bondEffectOverrides"] = json!({"bondeffect_kjerag": "bondeffect_kjerag_2"});
        let mut data = crate::resolve(&spec);
        let mut cells = vec![87; 19 * 21];
        for &(r, c) in blocked {
            for (dr, dc) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                cells[((r + dr) * 21 + c + dc) as usize] = 86;
            }
        }
        data["cells"] = json!(cells);
        let mut b = support::build(&spec, &data).unwrap();
        support::step(&mut b).unwrap();
        b.actors().iter().find(|a| a.key() == "enemy_9024_acsgnt").map(|a| a.tile())
    };
    assert_eq!(rises(&[]), Some((11, 6)));
    assert_eq!(rises(&[(10, 6)]), Some((11, 1)));
    assert_eq!(rises(&[(10, 6), (10, 1)]), None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skillful_reach_is_settled_as_the_recipient_lands() {
    const AURA: &str = "bond:skillfulShip";
    let units = json!([
        unit(1, SHARK, 10, 5, 0), unit(2, "chess_char_1_13_a", 10, 6, 0),
        unit(3, SHARK, 11, 7, 0), unit(4, SHARK, 9, 3, 0)
    ]);
    let covered = |b: &Battle| [0, 1, 2, 3].map(|i| has(b, i, AURA));
    let mut b = field(units.clone(), bond("skillfulShip", 2, 39));
    assert_eq!(covered(&b), [true, true, false, false]);
    b.retreat(1, DeathReason::Retreat, true, false);
    advance(&mut b, 0.2);
    assert_eq!([has(&b, 0, AURA), has(&b, 2, AURA)], [true, false]);
    b.gain_layers("skillfulShip", 1., true, Some(0), "test", None);
    advance(&mut b, 0.2);
    assert_eq!([has(&b, 0, AURA), has(&b, 2, AURA), has(&b, 3, AURA)], [true, true, false]);
    assert_eq!(covered(&field(units, bond("skillfulShip", 2, 40))), [true, true, true, false]);
}

// 风丸切换形态时清除全局增益，进出替身各触发一次倒地类特质。
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_doll_swap_fires_the_fall_garrison_both_ways() {
    let mut b = field(json!([unit(1, "chess_char_3_23_a", 10, 5, 0)]), bond("indomShip", 2, 0));
    assert!(b.enter_doll(0));
    assert_eq!(layers(&b, "indomShip"), 2.);
    for _ in 0..1200 {
        support::step(&mut b).unwrap();
        assert!(b.result.is_none());
    }
    assert_eq!(layers(&b, "indomShip"), 4.);
    assert!(b.enter_doll(0));
    assert_eq!(layers(&b, "indomShip"), 6.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_harmony_piece_gets_no_copy_of_the_siracusa_kill_garrison() {
    let gained = |id: &str| {
        let bonds = json!({
            "siracusaShip": {"active": true, "tier": 1, "count": 3, "layers": 0},
            "maniShip": {"active": true, "tier": 1, "count": 1, "layers": 0}
        });
        let mut b = field(json!([unit(1, "chess_char_6_06_b", 10, 5, 0), unit(2, id, 10, 7, 0)]), bonds);
        let enemy = slime(&b).unwrap();
        b.deal_damage(enemy, crate::support::ordinary_damage(Some(1), DamageType::True, 1e10));
        assert!(!b.actors()[enemy].alive);
        layers(&b, "siracusaShip")
    };
    assert_eq!(gained("chess_char_2_08_a"), 4.);
    assert_eq!(gained("chess_char_3_22_a"), 0.);
}

// 倒地等待再部署的干员仍占据原格。
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pepe_counts_the_fallen_piece_behind_her() {
    let mut behind = unit(2, SHARK, 10, 4, 0);
    behind["dir"] = json!("LEFT");
    let units = json!([unit(1, "chess_char_5_06_a", 10, 5, 0), behind]);
    let mut b = field(units, bond("egirShip", 3, 0));
    b.knock_out(1);
    let before = layers(&b, "egirShip");
    let enemy = slime(&b).unwrap();
    b.apply_status(Some(enemy), 0, StatusEvent::new(Status::Stun, 1.));
    assert_eq!(layers(&b, "egirShip") - before, 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemence_erosion_recovery_is_shared() {
    let units = json!([unit(1, "chess_char_6_04_a", 10, 5, 0), unit(2, "chess_char_6_04_a", 10, 4, 0)]);
    let mut b = field(units, json!({"egirShip": {"active": false, "tier": 0, "count": 2, "layers": 40}}));
    let e = slime(&b).unwrap();
    let mut burst = Buff::new("erosionBurst", json!({}));
    burst.left = 10.;
    b.actor_mut(e).put(burst);
    advance(&mut b, 1.);
    assert!((b.actors()[e].buff("erosionBurst").unwrap().left - 8.98).abs() < 1e-3);
}
