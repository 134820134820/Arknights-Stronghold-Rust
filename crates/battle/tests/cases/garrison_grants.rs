use crate::equipment_field::{setup, start};

// Granted garrison effects are not deduplicated: every granter gives its target its own copy, with its
// own per-battle cap.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

const SHARK: &str = "chess_char_1_03_a"; // 幽灵鲨
const AMIYA: &str = "chess_char_5_26_a"; // 阿米娅 garrison_114_a -> front garrison_235_a (+1)
const AMIYA_ELITE: &str = "chess_char_5_26_b"; // garrison_114_b -> front garrison_235_b (+2)
const LAPPLAND_ELITE: &str = "chess_char_6_06_b"; // 荒芜拉普兰德 garrison_79_b -> all 叙拉古 garrison_145_a

fn battle(pack: &Pack, units: &[(&str, i32, i32, &str)], bonds: Value) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units
        .iter()
        .enumerate()
        .map(|(i, (id, row, col, dir))| {
            json!({"uid":i + 1,"kind":"chess","chessId":id,"row":row,"col":col,"dir":dir,"items":[]})
        })
        .collect();
    spec["players"][0]["bonds"] = bonds;
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":true});
    spec["routes"] =
        json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":12,"interval":0.1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":100}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while !(0..units.len()).all(|i| b.actors().get(i).is_some_and(|a| a.alive)) {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    b
}

fn layers(b: &Battle, bond: &str) -> f64 {
    b.field_effects(0).layers.live(bond)
}

// 阿米娅 garrison_114: 「身前一格干员提升盟约层数时，每次提升的层数额外 +1 / +2」.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_elite_amiya_behind_one_operator_each_add_their_copy() {
    let pack = support::pack();
    let bonds = json!({"egirShip": {"active": true, "tier": 1, "count": 3, "layers": 0}});
    for (left, right, gained) in [
        (Some(AMIYA_ELITE), None, 3.),
        (Some(AMIYA), Some(AMIYA_ELITE), 4.),
        (Some(AMIYA_ELITE), Some(AMIYA_ELITE), 5.),
    ] {
        let mut units = vec![(SHARK, 10, 6, "RIGHT")];
        units.extend(left.map(|id| (id, 10, 5, "RIGHT")));
        units.extend(right.map(|id| (id, 9, 6, "UP")));
        let mut b = battle(pack, &units, bonds.clone());
        let before = layers(&b, "egirShip");
        assert_eq!(
            b.gain_layers("egirShip", 1., false, Some(0), "garrison", None),
            gained
        );
        assert_eq!(layers(&b, "egirShip") - before, gained);
    }
}

// garrison_145_a: each kill by the member, +4 叙拉古 layers, 40 a battle.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_elite_lappland_give_every_siracusa_member_two_kill_copies() {
    let pack = support::pack();
    let bonds = json!({"siracusaShip": {"active": true, "tier": 1, "count": 2, "layers": 0}});
    let units = [
        (LAPPLAND_ELITE, 10, 5, "RIGHT"),
        (LAPPLAND_ELITE, 10, 7, "RIGHT"),
    ];
    let mut b = battle(pack, &units, bonds);
    let kill = |b: &mut Battle| {
        let slime = loop {
            if let Some(i) = b
                .actors()
                .iter()
                .position(|a| a.key() == "enemy_1007_slime" && a.alive)
            {
                break i;
            }
            support::step(b).unwrap();
            assert!(b.time() < 10.);
        };
        let before = layers(b, "siracusaShip");
        let mut hit = DamageEvent::new(Some(0), DamageType::True, 1e6);
        hit.no_sp = true;
        b.deal_damage(slime, hit);
        assert!(!b.actors()[slime].alive);
        layers(b, "siracusaShip") - before
    };
    // Two copies: +4 +4 per kill, each copy capped at 40 on its own.
    for _ in 0..5 {
        assert_eq!(kill(&mut b), 8.);
    }
    assert_eq!(kill(&mut b), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sp_timing_garrison_samples_both_bonds_before_combat_grants() {
    for (id, key, bonds) in [
        (
            "chess_char_5_02_b",
            "garrison_189_b",
            ["ursusShip", "miraShip"],
        ),
        (
            "chess_char_4_02_b",
            "garrison_09_b",
            ["lethaniaShip", "arcaneShip"],
        ),
    ] {
        let mut spec = setup(id, &[]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(2);
        for (bond, count) in bonds.into_iter().zip([115, 35]) {
            spec["players"][0]["bonds"][bond] =
                json!({"active":true,"tier":1,"count":3,"layers":count});
        }
        let mut b = start(&spec);
        let bonus = |b: &Battle| {
            b.actors()[0]
                .buffs()
                .iter()
                .find(|x| x.key == format!("gar:{key}"))
                .unwrap()
                .mods()["spRecoveryFlat"]
                .as_f64()
                .unwrap()
        };
        assert_eq!(bonus(&b), 3.);
        let before = b.actors()[0].skill_points();
        assert_eq!(b.gain_temp_layers_at(0, bonds[0], 20., Some(0)), 20.);
        assert_eq!(
            b.gain_layers(bonds[1], 10., true, Some(0), "test", None),
            10.
        );
        for _ in 0..15 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.effects().layers.live(bonds[0]), 135.);
        assert_eq!(b.effects().layers.live(bonds[1]), 45.);
        assert_eq!(bonus(&b), 3.);
        if key == "garrison_189_b" {
            assert!((b.actors()[0].skill_points() - before - 2.).abs() < 1e-6);
        }
        // Layers already present when entering a new field do count.
        spec["players"][0]["bonds"][bonds[0]]["layers"] = json!(125);
        assert!((bonus(&start(&spec)) - 3.2).abs() < 1e-6);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sp_timing_leto_opening_grant_does_not_reprice_zima() {
    let mut spec = setup("chess_char_5_02_b", &[]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(2);
    spec["players"][0]["bonds"] = json!({
        "ursusShip":{"active":true,"tier":1,"count":3,"layers":52}
    });
    spec["players"][0]["units"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "uid":2,"kind":"chess","chessId":"chess_char_1_16_b","row":11,"col":5,
            "dir":"RIGHT","items":[],"skillIndex":1,"potential":2
        }));
    let b = start(&spec);
    assert_eq!(b.effects().layers.live("ursusShip"), 60.);
    let buff = b.actors()[0]
        .buffs()
        .iter()
        .find(|x| x.key == "gar:garrison_189_b")
        .unwrap();
    assert_eq!(buff.mods()["spRecoveryFlat"], 1.);
    assert_eq!(buff.mods()["atkPct"], 0.1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlynar_timed_garrison_samples_layers_once_per_deployment() {
    for initial in [0, 5] {
        let mut spec = setup("chess_char_4_13_b", &[]);
        spec["players"][0]["bonds"] =
            json!({"kazimierzShip":{"active":true,"tier":1,"count":2,"layers":initial}});
        let mut b = start(&spec);
        let bonus = |b: &Battle| {
            b.actors()[0]
                .buffs()
                .iter()
                .find(|x| x.key == "gar:garrison_71_b")
                .map(|x| x.mods()["hpFlat"].as_f64().unwrap())
                .unwrap_or(0.)
        };
        assert_eq!(bonus(&b), initial as f64 * 20.);
        let hp = b.actors()[0].max_hp();
        assert_eq!(
            b.gain_layers("kazimierzShip", 5., true, Some(0), "test", None),
            5.
        );
        for _ in 0..10 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(
            b.effects().layers.live("kazimierzShip"),
            initial as f64 + 5.
        );
        assert_eq!(bonus(&b), initial as f64 * 20.);
        assert_eq!(b.actors()[0].max_hp(), hp);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sp_timing_only_earlier_deployments_count_for_zima() {
    // Hellagur grants eight layers on deployment. Carried temporary layers
    // contribute just like permanent layers, unlike Leto's later opening grant.
    for (general_first, carried, expected) in [(false, 0, 1.), (true, 0, 1.2), (true, 8, 1.2)] {
        let mut spec = setup("chess_char_5_02_b", &[]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(2);
        spec["players"][0]["bonds"] = json!({
            "ursusShip":{"active":true,"tier":1,"count":3,"layers":52-carried,"tempLayers":carried}
        });
        let (row, col) = if general_first { (9, 4) } else { (11, 6) };
        spec["players"][0]["units"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "uid":2,"kind":"chess","chessId":"chess_char_4_03_b","row":row,"col":col,
                "dir":"RIGHT","items":[],"skillIndex":1,"potential":2
            }));
        let b = start(&spec);
        assert_eq!(b.effects().layers.live("ursusShip"), 60.);
        let buff = b.actors()[0]
            .buffs()
            .iter()
            .find(|x| x.key == "gar:garrison_189_b")
            .unwrap();
        assert!(
            (buff.mods()["spRecoveryFlat"].as_f64().unwrap() - expected).abs() < 1e-6,
            "general_first={general_first} {:?}",
            buff.mods()
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zima_counts_hellagur_but_not_letos_opening_grant() {
    // 46 permanent + 8 carried + 8 from Hellagur = 62 at Zima's birth.
    // Counting Leto early would give 70. Dropping either valid eight gives 54.
    let mut spec = setup("chess_char_5_02_b", &[]);
    let player = &mut spec["players"][0];
    player["units"][0]["skillIndex"] = json!(2);
    player["bonds"] = json!({
        "ursusShip":{"active":true,"tier":1,"count":3,"layers":46,"tempLayers":8}
    });
    player["units"].as_array_mut().unwrap().extend([
        json!({"uid":2,"kind":"chess","chessId":"chess_char_1_16_b","row":9,"col":3,
            "dir":"RIGHT","items":[],"skillIndex":1,"potential":2}),
        json!({"uid":3,"kind":"chess","chessId":"chess_char_4_03_b","row":9,"col":4,
            "dir":"RIGHT","items":[],"skillIndex":1,"potential":2}),
    ]);
    let b = start(&spec);
    assert_eq!(b.effects().layers.live("ursusShip"), 70.);
    let buff = b.actors()[0]
        .buffs()
        .iter()
        .find(|x| x.key == "gar:garrison_189_b")
        .unwrap();
    assert!((buff.mods()["spRecoveryFlat"].as_f64().unwrap() - 1.2).abs() < 1e-6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlynar_after_hellagur_samples_only_earlier_kazimierz_grants() {
    // Hellagur always lands first and grants Ursus. Only Gravel adds the
    // four Kazimierz layers needed to reach the first timed bonus at five.
    for (gravel_col, expected_hp) in [(4, 100.), (6, 0.)] {
        let mut spec = setup("chess_char_4_13_b", &[]);
        let player = &mut spec["players"][0];
        player["bonds"] = json!({
            "ursusShip":{"active":true,"tier":1,"count":3,"layers":0},
            "kazimierzShip":{"active":true,"tier":1,"count":2,"layers":1}
        });
        player["units"].as_array_mut().unwrap().extend([
            json!({"uid":2,"kind":"chess","chessId":"chess_char_4_03_b","row":9,"col":3,
                "dir":"RIGHT","items":[],"skillIndex":1,"potential":2}),
            json!({"uid":3,"kind":"chess","chessId":"chess_char_2_06_b","row":9,"col":gravel_col,
                "dir":"RIGHT","items":[],"skillIndex":0,"potential":2}),
        ]);
        let b = start(&spec);
        assert_eq!(b.effects().layers.live("ursusShip"), 8.);
        assert_eq!(b.effects().layers.live("kazimierzShip"), 5.);
        let bonus = b.actors()[0]
            .buffs()
            .iter()
            .find(|x| x.key == "gar:garrison_71_b")
            .map_or(0., |x| x.mods()["hpFlat"].as_f64().unwrap());
        assert_eq!(bonus, expected_hp, "Gravel column {gravel_col}");
    }
}
