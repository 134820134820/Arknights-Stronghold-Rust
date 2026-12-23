use crate::support;
use crate::trait_field::{build, spec, unit, wait_enemies};
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::DamageType;

fn lemuen_loss(pack: &Pack, module: &str, x: f64, wanted: bool, attack: bool) -> f64 {
    use simcore_engine::engine::Buff;
    let mut lemuen = unit(1, "chess_char_6_18_b", 10, 3, 0);
    lemuen["moduleId"] = json!(module);
    let mut spec = spec(json!([lemuen]), json!({}));
    spec["spawns"][0]["count"] = json!(1);
    let mut b = build(pack, &spec);
    let e = wait_enemies(&mut b, 1)[0];
    b.actor_mut(e).set_position((x, 10.));
    if wanted {
        b.actor_mut(e).put(Buff::new("lemuen:wanted", Value::Null));
    }
    let before = b.actors()[e].current_hp();
    let mut hit = DamageEvent::new(Some(0), DamageType::Phys, 1000.);
    hit.is_attack = attack;
    b.deal_damage(e, hit);
    before - b.actors()[e].current_hp()
}

// DEA-X 胜算: every hit she deals gains up to +15% with distance, growing from 1 to 4.5 tiles. It also
// adds 0.1 to the scale of her own hits on wanted enemies (1.25 + 0.1 at potential 6).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lemuen_dea_x_scales_damage_by_distance_and_her_wanted_bonus() {
    let pack = support::pack();
    const Y: &str = "uniequip_002_lemuen";
    const X: &str = "uniequip_003_lemuen";
    for (x, factor) in [(3.5, 1.), (5.75, 1. + 0.15 * 1.75 / 3.5), (9.0, 1.15)] {
        let base = lemuen_loss(pack, Y, x, false, false);
        let far = lemuen_loss(pack, X, x, false, false);
        assert!((far / base - factor).abs() < 1e-9, "x {x}: {far} / {base}");
    }
    let base = lemuen_loss(pack, Y, 3.5, true, true);
    let own = lemuen_loss(pack, X, 3.5, true, true);
    let plain = lemuen_loss(pack, X, 3.5, false, true);
    // DEA-Y keeps the base talent: damage_scale 1.18 for every Laterano hit
    assert!((base / plain - 1.18).abs() < 1e-9, "{base} / {plain}");
    assert!((own / plain - 1.35).abs() < 1e-9, "{own} / {plain}");
}

// Any Laterano hit on a wanted enemy is scaled, not only an attack or a skill hit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lemuen_wanted_bonus_scales_every_laterano_hit() {
    let pack = support::pack();
    const Y: &str = "uniequip_002_lemuen";
    let wanted = lemuen_loss(pack, Y, 3.5, true, false);
    let plain = lemuen_loss(pack, Y, 3.5, false, false);
    assert!((wanted / plain - 1.18).abs() < 1e-9, "{wanted} / {plain}");
}
