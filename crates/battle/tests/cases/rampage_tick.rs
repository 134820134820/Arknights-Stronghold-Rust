// 狂躁 burst ticks. On an operator they are sourceless true damage of the normal attack type and count
// for SP gained on being hit; on an enemy they are element damage and give no SP.
use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{AttackType, Battle};
use simcore_model::combat::DamageType;

const BRANCH: &str = "chess_char_1_01_a"; // 折桠 S1: 受击回复, 20 SP

fn battle(pack: &Pack) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid":1,"kind":"chess","chessId":BRANCH,"row":10,"col":5,"dir":"RIGHT","items":[],"skillIndex":0}
    ]);
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[9,9],"end":[9,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    support::build(&spec, &data).unwrap()
}

#[derive(Debug, Default)]
struct Ticks(Vec<(usize, DamageType, AttackType, bool, bool)>);

fn fill_rampage(b: &mut Battle, target: usize) {
    let mut hit = crate::support::ordinary_damage(None, DamageType::Element, 1_000_000.);
    hit.element = Some("rampage");
    b.deal_damage(target, hit);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rampage_ticks_charge_an_operators_sp_and_stay_bleeding_on_an_enemy() {
    let pack = support::pack();
    let mut b = battle(pack);
    let slime = |b: &Battle| {
        b.actors()
            .iter()
            .position(|a| a.key() == "enemy_1007_slime" && a.alive)
    };
    while slime(&b).is_none() || !b.actors()[0].alive {
        support::step(&mut b).unwrap();
    }
    let enemy = slime(&b).unwrap();
    b.hooks_mut()
        .on_damage_taken
        .on(1, false, |b, target, d, _| {
            if d.tags.contains(&"rampage") {
                let tick = (
                    target,
                    d.kind,
                    d.attack_type,
                    d.no_sp,
                    d.tags.contains(&"dot"),
                );
                b.content_mut().get_or_default::<Ticks>().0.push(tick);
            }
        });
    let sp = b.actors()[0].skill_point_ratio();
    fill_rampage(&mut b, 0);
    fill_rampage(&mut b, enemy);
    for _ in 0..(3.05 * 30.) as usize {
        support::step(&mut b).unwrap();
    }
    let ticks = &b.content_mut().get_or_default::<Ticks>().0;
    let operator: Vec<_> = ticks.iter().filter(|t| t.0 == 0).collect();
    let enemy: Vec<_> = ticks.iter().filter(|t| t.0 == enemy).collect();
    assert_eq!(operator.len(), 3);
    assert!(
        operator
            .iter()
            .all(|t| (t.1, t.2, t.3, t.4) == (DamageType::True, AttackType::Normal, false, false))
    );
    assert!(!enemy.is_empty());
    assert!(
        enemy
            .iter()
            .all(|t| (t.1, t.2, t.3, t.4) == (DamageType::Elemental, AttackType::Buff, true, true))
    );
    // One 受击 SP per tick: 3 of 20.
    assert!((b.actors()[0].skill_point_ratio() - sp - 3. / 20.).abs() < 1e-9);
}
