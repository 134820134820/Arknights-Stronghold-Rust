mod support;
use serde_json::{Value, json};
use simcore_engine::engine::{DamagePath, AttackType, Buff};
use simcore_model::combat::DamageType;

#[derive(Debug, Clone, PartialEq)]
struct Hit {
    target: usize,
    attack: bool,
    kind: DamageType,
    path: DamagePath,
    ty: AttackType,
}
#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn observe(key: &str, seconds: f64, kill: bool) -> Vec<Hit> {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("fixtures/crate.json")).unwrap()["spec"].take();
    let tiles = [(9, 9), (9, 8), (10, 9), (9, 10), (10, 8), (11, 9)];
    spec["players"][0]["units"] = tiles
        .iter()
        .enumerate()
        .map(|(i, &(row, col))| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a",
               "row": row, "col": col, "dir": "RIGHT", "items": []})
        })
        .collect();
    spec["spawns"] = json!([
        {"time":0,"enemyKey":key,"count":1,"interval":1,"routeIndex":0},
        {"time":75,"enemyKey":"enemy_1050_lslime","count":1,"routeIndex":0}
    ]);
    spec["enemyOverrides"] = json!({key:{"stats":{"maxHp":1e7}}});
    if key == "enemy_1431_lrmzrd" {
        spec["spawns"][1] =
            json!({"time":0,"enemyKey":"enemy_1428_lrsoul","count":1,"routeIndex":0});
    }
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, d| {
        if !b.actors()[j].is_enemy() || (d.source.is_none() && d.kind == DamageType::True) {
            b.content_mut().get_or_default::<Hits>().0.push(Hit {
                target: j,
                attack: d.is_attack(),
                kind: d.kind,
                path: d.path,
                ty: d.attack_type,
            });
        }
    });
    b.hooks_mut().on_element_hit.on(0, false, |b, j, d| {
        b.content_mut().get_or_default::<Hits>().0.push(Hit {
            target: j,
            attack: d.is_attack(),
            kind: d.kind,
            path: d.path,
            ty: d.attack_type,
        });
    });
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat":1e9,"atkMul":0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    let mut held = false;
    let mut killed = false;
    while b.time() < seconds && b.result.is_none() {
        support::step(&mut b).unwrap();
        if let Some(i) =
            (0..b.actors().len()).find(|&i| b.actors()[i].key() == key && b.actors()[i].is_alive())
        {
            if let Some(j) =
                (0..b.actors().len()).find(|&j| b.actors()[j].key() == "enemy_1428_lrsoul")
            {
                b.actor_mut(j).set_position((9., 9.));
            }
            if !held && (key != "enemy_1309_mhboar_2" || b.time() > 1.) {
                b.actor_mut(i).set_position((9., 9.));
                let mut f = Buff::new("test:hold", Value::Null);
                f.persist = true;
                f.flags = json!({"noMove":true});
                b.actor_mut(i).put(f);
                held = true;
            }
            if kill && !killed && b.time() > 3. {
                b.lose_hp(i, 1e7, None, &[]);
                killed = true;
            }
        }
    }
    assert!(held, "{key}");
    b.content_mut().get_or_default::<Hits>().0.clone()
}

use DamagePath::{Melee, Ranged, NotApplicable};
use AttackType::{Buff as BuffHit, Normal, Splash};
use DamageType::{Arts, Phys, True};

fn expect(hits: &[Hit], attack: bool, kind: DamageType, path: DamagePath, ty: AttackType) {
    assert!(
        hits.iter()
            .any(|h| (h.attack, h.kind, h.path, h.ty) == (attack, kind, path, ty)),
        "missing {attack:?} {kind:?} {path:?} {ty:?} among {} hits",
        hits.len()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rockfall_and_tidewater() {
    let key = "enemy_1521_dslily";
    let hits = observe(key, 65., false);
    expect(&hits, false, Phys, Ranged, Normal);
    expect(&hits, false, Arts, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pipe_and_string_shots() {
    for key in ["enemy_9021_acduml", "enemy_9022_acdumm"] {
        let hits = observe(key, 14., false);
        expect(&hits, true, Arts, Ranged, Normal);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cocoon_shot() {
    for key in ["enemy_9035_acspider", "enemy_9035_acspider_2"] {
        let hits = observe(key, 12., false);
        expect(&hits, true, Phys, Ranged, Normal);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn eel_lightning_and_discharge() {
    let key = "enemy_9037_aceel_2";
    let hits = observe(key, 46., false);
    expect(&hits, false, Arts, Ranged, Normal);
    expect(&hits, false, Arts, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn charged_melee_and_triple_shot() {
    let key = "enemy_1513_dekght";
    let hits = observe(key, 38., false);
    expect(&hits, false, Phys, Melee, Normal);
    expect(&hits, false, Phys, Melee, Splash);
    let h = observe("enemy_1513_dekght_2", 36., false);
    let shots: Vec<_> = h.iter().filter(|x| !x.attack && x.kind == Arts).collect();
    assert!(!shots.is_empty());
    assert_eq!(shots[0].ty, Splash);
    assert!(shots.iter().all(|x| x.path == Ranged));
    assert!(
        shots
            .windows(2)
            .any(|w| w[0].ty == Splash && w[1].ty == Normal && w[0].target != w[1].target)
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_tile_shot_and_lasso() {
    let key = "enemy_9033_acdeer";
    let hits = observe(key, 58., false);
    expect(&hits, true, Phys, Ranged, Normal);
    expect(&hits, false, Arts, Ranged, BuffHit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn catapult_stones() {
    let key = "enemy_10162_mnctpt";
    let hits = observe(key, 19., false);
    expect(&hits, true, Phys, Ranged, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn orbiting_fireball() {
    let key = "enemy_1431_lrmzrd";
    let hits = observe(key, 20., false);
    expect(&hits, false, Arts, Ranged, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn delayed_artillery() {
    let key = "enemy_1112_emppnt";
    let hits = observe(key, 22., false);
    expect(&hits, false, Phys, Ranged, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_equipment_strike() {
    let key = "enemy_9032_aclionk";
    let hits = observe(key, 48., false);
    expect(&hits, false, Phys, Ranged, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pompeii_burn_and_blast() {
    let key = "enemy_1050_lslime";
    let hits = observe(key, 26., false);
    expect(&hits, false, Arts, NotApplicable, BuffHit);
    expect(&hits, false, Arts, NotApplicable, Splash);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn parasite_tick() {
    let key = "enemy_9007_acelem";
    let hits = observe(key, 13., false);
    expect(&hits, false, Arts, NotApplicable, BuffHit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn boiling_aura() {
    let key = "enemy_10054_cjhot";
    let hits = observe(key, 11., false);
    expect(&hits, false, Arts, NotApplicable, BuffHit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drift_sand() {
    let key = "enemy_1509_mousek";
    let hits = observe(key, 35., false);
    expect(&hits, false, Phys, NotApplicable, Splash);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn xi_cross_and_shield_burst() {
    let key = "enemy_1517_xi";
    let hits = observe(key, 58., false);
    expect(&hits, false, Arts, Ranged, Splash);
    expect(&hits, false, Arts, Melee, Splash);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vine_splash() {
    let key = "enemy_10067_ftsjc";
    let hits = observe(key, 17., false);
    expect(&hits, false, Arts, Melee, Splash);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tea_projectile_and_death() {
    let key = "enemy_1203_sfhu";
    let hits = observe(key, 9., true);
    expect(&hits, false, Arts, Ranged, Normal);
    expect(&hits, false, Arts, NotApplicable, Splash);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn death_projectile_splash() {
    for key in [
        "enemy_1067_snslime_2",
        "enemy_1424_lrboom",
        "enemy_1021_bslime",
    ] {
        let hits = observe(key, 9., true);
        expect(&hits, false, Phys, NotApplicable, Splash);
    }
    expect(
        &observe("enemy_1385_winbom", 9., true),
        false,
        Arts,
        NotApplicable,
        Splash,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pilot_bomb_and_decay() {
    let key = "enemy_1512_mcmstr";
    let hits = observe(key, 17., true);
    expect(&hits, false, Phys, Melee, Normal);
    expect(&hits, false, True, NotApplicable, BuffHit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn boar_charge() {
    let key = "enemy_1309_mhboar_2";
    let hits = observe(key, 14., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drill_cross() {
    let key = "enemy_1320_wdrrl_2";
    let hits = observe(key, 27., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn stun_attack() {
    let key = "enemy_1362_dfat";
    let hits = observe(key, 26., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn armor_piercing() {
    let key = "enemy_1516_jakill";
    let hits = observe(key, 40., true);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn circle_and_blink() {
    let key = "enemy_1525_blkswb";
    let hits = observe(key, 24., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn echo_pulse() {
    let key = "enemy_9023_acdums";
    let hits = observe(key, 35., false);
    expect(&hits, false, Arts, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn multi_combat() {
    let key = "enemy_10027_vtsk";
    let hits = observe(key, 26., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rotation() {
    let key = "enemy_10116_ymgtop";
    let hits = observe(key, 28., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lancer_rush() {
    let key = "enemy_1072_dlancer";
    let hits = observe(key, 21., false);
    expect(&hits, false, Phys, Melee, Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn elemental_buildup_has_no_attack_class() {
    for key in [
        "enemy_10054_cjhot",
        "enemy_10067_ftsjc",
        "enemy_10034_cnvsax",
    ] {
        let hits = observe(key, 32., false);
        expect(&hits, false, DamageType::Element, NotApplicable, AttackType::None);
    }
}
