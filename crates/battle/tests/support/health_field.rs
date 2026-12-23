use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::Battle;

pub(crate) fn setup(id: &str, skill: usize, module: Option<&str>, foe: &str) -> (Battle, usize) {
    setup_extra(id, skill, module, foe, None, false)
}

pub(crate) fn setup_extra(
    id: &str,
    skill: usize,
    module: Option<&str>,
    foe: &str,
    token: Option<&str>,
    watch: bool,
) -> (Battle, usize) {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"]
            .take();
    let mut unit = json!({"uid":1,"kind":"chess","chessId":id,"row":9,"col":2,"dir":"RIGHT","items":[],"skillIndex":skill,"potential":6});
    if id.starts_with("char_") {
        unit["chessId"] = json!("chess_char_6_diy1_b");
        unit["diy"] = json!({"charId":id,"skillIndex":skill,"uniEquipId":module});
    }
    spec["players"][0]["units"] = json!([unit]);
    if let Some(t) = token {
        spec["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"token","tokenId":t,"ownerUid":1,"row":9,"col":4,"dir":"RIGHT","items":[]}));
    }
    spec["players"][0]["bonds"] = json!({});
    spec["routes"][0]["start"] = json!([9, 8]);
    spec["routes"][0]["end"] = json!([9, 1]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":foe,"count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({(foe):{"stats":{"atk":100,"maxHp":100000,"moveSpeed":0.001}}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    if watch {
        observe(&mut b, 0);
    }
    step(&mut b, 12);
    let e = b
        .actors()
        .iter()
        .position(|a| a.alive && a.is_enemy())
        .unwrap();
    (b, e)
}

pub(crate) fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

pub(crate) fn held(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

pub(crate) fn silent_to(b: &mut Battle, i: usize, ratio: f64) {
    let a = &b.actors()[i];
    let loss = a.hp() - a.max_hp() * ratio;
    assert!(loss > 0.);
    let removed = b.apply_skipped_loss(i, loss, None, &[]);
    assert!((removed - loss).abs() < 1e-6);
}

pub(crate) fn with_mon3tr() -> (Battle, usize, usize) {
    use simcore_engine::engine::SummonPlacement;
    let (mut b, e) = setup(
        "char_003_kalts",
        2,
        Some("uniequip_002_kalts"),
        "enemy_1007_slime",
    );
    // The season has no deployable Mon3tr row. Exercise the real board-token installer
    // with the PHY-X half-HP talent and a stationary host definition.
    let owner = b.actors()[0].unit_content().unwrap();
    let mut token = (*owner).clone();
    token.id = "token_10002_kalts_mon3tr".into();
    token.skill = None;
    let talent = json!({"talents":[{"bb":{"hp_ratio":0.5,"value":1200.,"stun":3.}}]});
    assert!((owner.board_token.unwrap())(owner, &mut token, &talent).unwrap());
    let m = b
        .spawn_token(
            std::rc::Rc::new(token),
            json!("mon"),
            Some(0),
            (9, 7),
            SummonPlacement::Mobile { x: 7., y: 9. },
        )
        .unwrap();
    (b, m, e)
}

#[derive(Default, Debug)]
pub(crate) struct Notices(pub(crate) usize);

pub(crate) fn observe(b: &mut Battle, target: usize) {
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |b, j, hit, _| {
            if j == target && hit.source.is_none_or(|i| i == target) {
                b.content_mut().get_or_default::<Notices>().0 += 1;
            }
        });
}
