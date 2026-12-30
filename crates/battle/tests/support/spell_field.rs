use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

pub(crate) fn probe_sp_unlock(b: &mut Battle) {
    b.actor_mut(0).put(simcore_engine::engine::Buff::new(
        "test:sp-probe", json!({"spRecoveryFinal": 29.}),
    ));
}

/// `unit` on (9,3) facing right; `enemies` spawn at 0.1 s on row 9 and barely move.
pub(crate) fn setup(
    pack: &simcore::pack::Pack,
    unit: Option<(&str, usize)>,
    enemies: &[&str],
    spawn_col: i32,
    edit: impl FnOnce(&mut Value),
) -> Battle {
    build(pack, spec(unit, enemies, spawn_col), edit)
}

pub(crate) fn spec(unit: Option<(&str, usize)>, enemies: &[&str], spawn_col: i32) -> Value {
    let mut spec = crate::base_spec();
    if let Some((chess, skill)) = unit {
        spec["players"][0]["units"] = json!([{
            "uid": 1, "kind": "chess", "chessId": chess, "row": 9, "col": 3, "dir": "RIGHT",
            "items": [], "skillIndex": skill, "potential": 6
        }]);
        if chess.starts_with("char_") {
            let pick = &mut spec["players"][0]["units"][0];
            pick["chessId"] = json!("chess_char_6_diy1_a");
            pick["diy"] = json!({"charId":chess, "skillIndex":skill});
        }
    }
    spec["routes"][0]["start"] = json!([9, spawn_col]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!(
        enemies
            .iter()
            .map(|key| json!({"time": 0.1, "enemyKey": key, "count": 1, "interval": 0.1, "routeIndex": 0}))
            .collect::<Vec<_>>()
    );
    let mut overrides = json!({});
    for key in enemies {
        overrides[*key] = json!({"stats": {"maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001}});
    }
    spec["enemyOverrides"] = overrides;
    spec
}

pub(crate) fn build(
    pack: &simcore::pack::Pack,
    spec: Value,
    edit: impl FnOnce(&mut Value),
) -> Battle {
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    edit(&mut data);
    support::build(&spec, &data).unwrap()
}

pub(crate) fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

pub(crate) fn field(chess: &str, skill: usize) -> Battle {
    let mut b = setup(
        support::pack(),
        Some((chess, skill)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    step(&mut b, 14);
    assert!(b.actors().iter().any(|a| a.is_enemy() && a.alive));
    b
}

pub(crate) fn cast(b: &mut Battle) {
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
}

pub(crate) fn enemy(b: &Battle) -> usize {
    b.actors()
        .iter()
        .position(|a| a.is_enemy() && a.alive)
        .unwrap()
}

#[derive(Debug, Default)]
pub(crate) struct Landings(pub(crate) Vec<u32>);

pub(crate) fn watch(b: &mut Battle) {
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0)
            && b.actors()[j].is_enemy()
            && matches!(d.kind, DamageType::Phys | DamageType::Arts)
        {
            let frame = (b.time() * 30.).round() as u32;
            b.content_mut().get_or_default::<Landings>().0.push(frame);
        }
    });
}

pub(crate) fn impacts(chess: &str, index: usize, force: bool) -> Vec<u32> {
    let mut b = setup(
        support::pack(),
        Some((chess, index)),
        &["enemy_1007_slime"],
        if chess == "chess_char_1_20_a" { 3 } else { 4 },
        |_| {},
    );
    watch(&mut b);
    if force {
        step(&mut b, 80);
        cast(&mut b);
        b.content_mut().get_or_default::<Landings>().0.clear();
    }
    step(&mut b, 85);
    b.content_mut().get_or_default::<Landings>().0.clone()
}

pub(crate) fn skill_timing(
    chess: &str,
    index: usize,
) -> Option<simcore_model::wave_content::AttackTiming> {
    let b = field(chess, index);
    let u = &b.actors()[0];
    let id = &u.skill_definition().unwrap().id;
    u.unit_content()
        .unwrap()
        .attack_windup
        .as_ref()?
        .skills
        .iter()
        .find(|row| &row.0 == id)?
        .1
}

pub(crate) fn healing_times(unit: &str, skill: usize, activate: bool) -> Vec<u32> {
    let mut b = field(unit, skill);
    if activate {
        cast(&mut b);
    }
    step(&mut b, 55);
    assert_eq!(b.actors()[0].active, activate);
    b.hooks_mut()
        .on_attack_heal
        .on(0, false, |b, i, _, _, _, _| {
            if i == 0 {
                let now = (b.time() * 30.).round() as u32;
                b.content_mut()
                    .get_or_default::<Landings>()
                    .0
                    .push(now - 69);
            }
        });
    b.lose_hp(0, b.actors()[0].max_hp() * 0.85, None, &[]);
    step(&mut b, 120);
    b.content_mut().get_or_default::<Landings>().0.clone()
}
