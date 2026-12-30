mod support;
use serde_json::{Value, json};
use simcore_engine::engine::{DamagePath, AttackType, DamageEvent, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;
#[derive(Default, Debug)]
struct Log(
    Vec<(
        Vec<&'static str>,
        DamageType,
        bool,
        DamagePath,
        AttackType,
    )>,
);
fn record(b: &mut simcore_engine::engine::Battle, j: usize, d: &DamageEvent) {
    if b.actors()[j].is_enemy() {
        let entry = (d.tags.clone(), d.kind, d.is_attack(), d.path, d.attack_type);
        let hits = &mut b.content_mut().get_or_default::<Log>().0;
        if !hits.contains(&entry) {
            hits.push(entry)
        }
    }
}
fn run(id: &str, skill: usize, col: i32) -> Log {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("fixtures/crate.json")).unwrap()["spec"].take();
    let mut pick = json!({"uid":1,"kind":"chess","chessId":id,"row":9,"col":3,"dir":"RIGHT","items":[],"potential":6,"skillIndex":skill});
    if id.starts_with("char_") {
        pick["chessId"] = json!("chess_char_6_diy1_a");
        pick["diy"] = json!({"charId":id,"skillIndex":skill});
    }
    spec["players"][0]["units"] = json!([pick]);
    spec["players"][0]["bonds"] = json!({});
    spec["routes"][0]["start"] = json!([9, col]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] =
        json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":5,"interval":0.1,"routeIndex":0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime":{"stats":{"maxHp":1e7,"atk":150,"moveSpeed":0.015}}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut()
        .on_damage_hit
        .on(0, false, |b, j, d| record(b, j, d));
    b.hooks_mut()
        .on_element_hit
        .on(0, false, |b, j, d| record(b, j, d));
    for frame in 0..1200 {
        if frame == 35 || frame == 500 {
            b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        }
        if b.result.is_some() {
            break;
        }
        support::step(&mut b).unwrap();
    }
    std::mem::take(b.content_mut().get_or_default::<Log>())
}

impl Log {
    fn expect(
        &self,
        tag: &str,
        kind: DamageType,
        attack: bool,
        path: DamagePath,
        ty: AttackType,
    ) {
        assert!(
            self.0.iter().any(|(tags, k, a, p, t)| {
                (tag.is_empty() || tags.contains(&tag))
                    && (*k, *a, *p, *t) == (kind, attack, path, ty)
            }),
            "missing {tag} {kind:?} {attack} {path:?} {ty:?} in {self:?}"
        );
    }
}
use DamagePath::{Melee, Ranged, NotApplicable};
use DamageType::{Arts, Element, Elemental, Phys, True};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acnipe_damage_nodes() {
    let hits = run("char_611_acnipe", 2, 4);
    hits.expect(
        "acnipe:extra",
        Phys,
        false,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acpion_damage_nodes() {
    let hits = run("char_608_acpion", 2, 4);
    hits.expect("slash", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn archet_damage_nodes() {
    let hits = run("chess_char_3_16_a", 0, 4);
    hits.expect(
        "archetScatter",
        Phys,
        false,
        Ranged,
        AttackType::Normal,
    );
    let hits = run("chess_char_3_16_a", 1, 4);
    hits.expect(
        "archetPursuit",
        Phys,
        false,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn brigid_damage_nodes() {
    let hits = run("chess_char_3_15_a", 1, 4);
    hits.expect("brigid:cut", Phys, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_damage_nodes() {
    let hits = run("char_245_cello", 0, 4);
    hits.expect("talent", Element, false, NotApplicable, AttackType::None);
    hits.expect("skill", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cetsyr_damage_nodes() {
    let hits = run("chess_char_6_12_a", 1, 4);
    hits.expect("mote", True, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_damage_nodes() {
    let hits = run("char_010_chen", 1, 4);
    hits.expect("skill", Arts, false, Melee, AttackType::Normal);
    hits.expect("skill", Phys, false, Melee, AttackType::Normal);
    let hits = run("char_010_chen", 2, 4);
    hits.expect("slash", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn huang_damage_nodes() {
    let hits = run("char_017_huang", 2, 4);
    hits.expect("skill", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nearl2_damage_nodes() {
    let hits = run("chess_char_6_05_a", 2, 4);
    hits.expect("burst", True, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aglna2_damage_nodes() {
    let hits = run("char_1015_aglna2", 0, 4);
    hits.expect("addition", Arts, false, Ranged, AttackType::Addition);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn siege2_damage_nodes() {
    let hits = run("chess_char_5_14_a", 0, 4);
    hits.expect("skill", True, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed2_damage_nodes() {
    let hits = run("char_1020_reed2", 1, 4);
    hits.expect("fireball", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn texas2_damage_nodes() {
    let hits = run("char_1028_texas2", 2, 4);
    hits.expect("burst", Arts, false, Melee, AttackType::Normal);
    hits.expect("swordRain", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn excu2_damage_nodes() {
    let hits = run("char_1032_excu2", 2, 4);
    hits.expect("verdict", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swire2_damage_nodes() {
    let hits = run("char_1033_swire2", 1, 4);
    hits.expect("trap", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdel_damage_nodes() {
    let hits = run("char_1035_wisdel", 0, 4);
    hits.expect(
        "wisdel:shock",
        Phys,
        false,
        Ranged,
        AttackType::Normal,
    );
    hits.expect(
        "wisdel:shadow",
        Arts,
        false,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn whitw2_damage_nodes() {
    let hits = run("chess_char_6_06_a", 2, 4);
    hits.expect("droneAttack", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze2_damage_nodes() {
    let hits = run("chess_char_6_02_a", 0, 4);
    hits.expect("blazeMelt", Elemental, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angel2_damage_nodes() {
    let hits = run("char_1041_angel2", 2, 4);
    hits.expect("delivery", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phatm2_damage_nodes() {
    let hits = run("chess_char_6_07_a", 2, 4);
    hits.expect("talent", Element, false, NotApplicable, AttackType::None);
    hits.expect("phatm2:theatre", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leizi2_damage_nodes() {
    let hits = run("char_1043_leizi2", 0, 4);
    hits.expect("leizi2:s1", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn svash2_damage_nodes() {
    let hits = run("chess_char_5_08_a", 2, 5);
    hits.expect("", Phys, true, Melee, AttackType::Normal);
    let hits = run("chess_char_5_08_a", 1, 4);
    hits.expect("svash2", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sbell2_damage_nodes() {
    let hits = run("chess_char_5_07_a", 0, 4);
    hits.expect("skill", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn halo2_damage_nodes() {
    let hits = run("chess_char_5_18_a", 0, 4);
    hits.expect("chain", Arts, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen3_damage_nodes() {
    let hits = run("char_1050_chen3", 1, 4);
    hits.expect("chen3:slash", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kalts2_damage_nodes() {
    let hits = run("char_1052_kalts2", 1, 4);
    hits.expect("kalts2:s2", True, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ifrit_damage_nodes() {
    let hits = run("char_134_ifrit", 2, 4);
    hits.expect("ifrit:scorch", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hsguma_damage_nodes() {
    let hits = run("char_136_hsguma", 2, 4);
    hits.expect("skill", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crosly_damage_nodes() {
    let hits = run("char_1502_crosly", 1, 4);
    hits.expect("crosly:blast", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn amgoat_damage_nodes() {
    let hits = run("chess_char_4_02_a", 1, 4);
    hits.expect(
        "amgoat:ignite",
        Arts,
        true,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chyue_damage_nodes() {
    let hits = run("char_2024_chyue", 1, 4);
    hits.expect("skill", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mostma_damage_nodes() {
    let hits = run("char_213_mostma", 1, 4);
    hits.expect("timeLock", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podego_damage_nodes() {
    let hits = run("chess_char_2_13_a", 1, 4);
    hits.expect("zone", Arts, false, Ranged, AttackType::Buff);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_damage_nodes() {
    let hits = run("chess_char_5_04_a", 1, 4);
    hits.expect("thorns:spike", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phenxi_damage_nodes() {
    let hits = run("char_300_phenxi", 1, 4);
    hits.expect("phenxi:mark", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jaksel_damage_nodes() {
    let hits = run("chess_char_1_12_a", 1, 4);
    hits.expect(
        "jaksel:counter",
        Phys,
        false,
        Melee,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saga_damage_nodes() {
    let hits = run("char_362_saga", 1, 4);
    hits.expect("saga:s2", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gdglow_damage_nodes() {
    let hits = run("char_377_gdglow", 0, 4);
    hits.expect(
        "gdglow:drone",
        Arts,
        false,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn irene_damage_nodes() {
    let hits = run("chess_char_5_03_a", 2, 4);
    hits.expect("skill", Phys, false, Melee, AttackType::Normal);
    hits.expect(
        "irene:penetration",
        Phys,
        false,
        Melee,
        AttackType::Normal,
    );
    hits.expect(
        "irene:penetration",
        Phys,
        false,
        Ranged,
        AttackType::Normal,
    );
    hits.expect("skill", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_damage_nodes() {
    let hits = run("chess_char_4_05_a", 2, 4);
    hits.expect("weedy:nitro", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kjera_damage_nodes() {
    let hits = run("chess_char_3_08_a", 1, 4);
    hits.expect("kjera:drone", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kazema_damage_nodes() {
    let hits = run("chess_char_3_23_a", 1, 4);
    hits.expect("talent", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn liesel_damage_nodes() {
    let hits = run("chess_char_2_07_a", 1, 4);
    hits.expect("dot", Arts, false, Ranged, AttackType::Buff);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn horn_damage_nodes() {
    let hits = run("char_4039_horn", 1, 4);
    hits.expect(
        "hornOverload",
        Arts,
        false,
        Ranged,
        AttackType::Splash,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn doroth_damage_nodes() {
    let hits = run("char_4048_doroth", 0, 5);
    hits.expect("doroth:trap", Phys, false, Melee, AttackType::Normal);
    let hits = run("char_4048_doroth", 2, 5);
    hits.expect("doroth:trap", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bgsnow_damage_nodes() {
    let hits = run("chess_char_5_23_a", 1, 4);
    hits.expect("bgsnow:precis", Phys, false, Ranged, AttackType::Buff);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_damage_nodes() {
    let hits = run("char_4056_titi", 0, 4);
    hits.expect("titiStill", Arts, false, Ranged, AttackType::Buff);
    hits.expect("titiDream", Arts, false, Ranged, AttackType::Buff);
    let hits = run("char_4056_titi", 2, 4);
    hits.expect("titiWake", Arts, false, Ranged, AttackType::Buff);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn qiubai_damage_nodes() {
    let hits = run("chess_char_4_23_a", 1, 4);
    hits.expect("skill", Arts, false, Melee, AttackType::Normal);
    hits.expect("skill", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ines_damage_nodes() {
    let hits = run("char_4087_ines", 2, 4);
    hits.expect(
        "sentryRecall",
        Phys,
        false,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blkkgt_damage_nodes() {
    let hits = run("chess_char_6_14_a", 2, 4);
    hits.expect("slash", Phys, false, Melee, AttackType::Normal);
    hits.expect("slash", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zuole_damage_nodes() {
    let hits = run("char_4121_zuole", 2, 4);
    hits.expect("skill", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn udflow_damage_nodes() {
    let hits = run("chess_char_3_10_a", 1, 4);
    hits.expect("dot", Arts, false, NotApplicable, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn narant_damage_nodes() {
    let hits = run("char_4138_narant", 1, 4);
    hits.expect(
        "narant:comeback",
        Phys,
        true,
        Ranged,
        AttackType::Normal,
    );
    let hits = run("char_4138_narant", 2, 4);
    hits.expect("narant:blast", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nymph_damage_nodes() {
    let hits = run("chess_char_6_10_a", 1, 4);
    hits.expect("", Element, false, NotApplicable, AttackType::None);
    hits.expect("elementDmg", Elemental, false, NotApplicable, AttackType::Buff);
    let hits = run("chess_char_6_10_a", 0, 4);
    hits.expect("skill", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn morphs_damage_nodes() {
    let hits = run("char_4152_morphs", 2, 4);
    hits.expect("morphs:hazard", Arts, false, NotApplicable, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn caledo_damage_nodes() {
    let hits = run("chess_char_1_20_a", 1, 4);
    hits.expect("", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_damage_nodes() {
    let hits = run("chess_char_6_11_a", 2, 4);
    hits.expect("haruka:float", Arts, false, NotApplicable, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantra_damage_nodes() {
    let hits = run("chess_char_6_09_a", 0, 4);
    hits.expect("mantra", Element, false, NotApplicable, AttackType::None);
    hits.expect("mantra", Elemental, false, Ranged, AttackType::Normal);
    let hits = run("chess_char_6_09_a", 1, 4);
    hits.expect("chain", Arts, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flamtl_damage_nodes() {
    let hits = run("chess_char_5_24_a", 2, 4);
    hits.expect("riposte", Phys, true, Melee, AttackType::Normal);
    let hits = run("chess_char_5_24_a", 1, 4);
    hits.expect("redPine", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snhunt_damage_nodes() {
    let hits = run("chess_char_2_05_a", 1, 4);
    hits.expect("cloudbeast", Phys, false, Ranged, AttackType::Normal);
    hits.expect("snhunt", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aphris_damage_nodes() {
    let hits = run("char_4229_aphris", 1, 4);
    hits.expect("aphris:beam", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemnt_damage_nodes() {
    let hits = run("chess_char_6_04_a", 1, 4);
    hits.expect("clemnt:splash", Phys, true, Melee, AttackType::Splash);
    hits.expect(
        "clemnt:vortex:erosion",
        Element,
        false,
        NotApplicable,
        AttackType::None,
    );
    hits.expect("clemnt:vortex", Phys, false, NotApplicable, AttackType::Normal);
    let hits = run("chess_char_6_04_a", 0, 4);
    hits.expect("clemnt:rider", Element, false, NotApplicable, AttackType::None);
    let hits = run("chess_char_6_04_a", 2, 4);
    hits.expect("clemnt:bomb", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thumpy_damage_nodes() {
    let hits = run("char_4235_thumpy", 0, 4);
    hits.expect("thumpy:theory", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_damage_nodes() {
    let hits = run("chess_char_5_25_a", 0, 4);
    hits.expect("tocka:snow", Phys, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn oxi_damage_nodes() {
    let hits = run("chess_char_6_16_a", 2, 4);
    hits.expect("oxi:burn", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vigil_damage_nodes() {
    let hits = run("chess_char_3_14_a", 2, 4);
    hits.expect("vigilBonus", Arts, false, Ranged, AttackType::Normal);
    hits.expect("vigilBonus", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pasngr_damage_nodes() {
    let hits = run("chess_char_4_24_a", 2, 4);
    hits.expect("storm", Arts, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn christ_damage_nodes() {
    let hits = run("chess_char_2_09_a", 0, 4);
    hits.expect("", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cqbw_damage_nodes() {
    let hits = run("chess_char_4_17_a", 1, 4);
    hits.expect("cqbw:mine", Phys, false, Melee, AttackType::Normal);
    let hits = run("chess_char_4_17_a", 2, 4);
    hits.expect("cqbw:d12", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dminon_damage_nodes() {
    let hits = run("char_4246_dminon", 0, 4);
    hits.expect(
        "dminon:collapse",
        Arts,
        false,
        Melee,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ebnhlz_damage_nodes() {
    let hits = run("chess_char_4_01_a", 1, 4);
    hits.expect(
        "ebnhlz:flashback",
        Arts,
        false,
        Melee,
        AttackType::Normal,
    );
    let hits = run("chess_char_4_01_a", 0, 4);
    hits.expect(
        "ebnhlz:energy",
        Arts,
        true,
        Ranged,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn headb2_damage_nodes() {
    let hits = run("chess_char_5_02_a", 2, 4);
    hits.expect("headb2Hammer", Phys, false, Melee, AttackType::Normal);
    hits.expect("headb2Hammer", Phys, false, Melee, AttackType::Splash);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaitou_damage_nodes() {
    let hits = run("chess_char_2_01_a", 0, 4);
    hits.expect("kaitou:apop", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lmlee_damage_nodes() {
    let hits = run("chess_char_5_19_a", 1, 4);
    hits.expect("lmlee:burst", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pianst_damage_nodes() {
    let hits = run("chess_char_3_01_a", 1, 4);
    hits.expect("skill", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pithst_damage_nodes() {
    let hits = run("chess_char_3_22_a", 0, 4);
    hits.expect("pithst", Element, false, NotApplicable, AttackType::None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saileach_damage_nodes() {
    let hits = run("char_479_sleach", 2, 4);
    hits.expect(
        "sleach:strike",
        Phys,
        false,
        Melee,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sntlla_damage_nodes() {
    let hits = run("chess_char_4_27_a", 1, 4);
    hits.expect("iceSpike", Arts, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn specter2_damage_nodes() {
    let hits = run("chess_char_4_10_a", 1, 4);
    hits.expect("embrace", Arts, false, NotApplicable, AttackType::Buff);
    let hits = run("chess_char_4_10_a", 2, 4);
    hits.expect("ghost2Weight", Phys, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn veen_damage_nodes() {
    let hits = run("chess_char_4_04_a", 2, 4);
    hits.expect("veen", Arts, true, Ranged, AttackType::Normal);
    hits.expect("veenWar", Arts, false, NotApplicable, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vulpis_damage_nodes() {
    let hits = run("chess_char_3_13_a", 1, 4);
    hits.expect(
        "vulpisTorture",
        Arts,
        false,
        Melee,
        AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_damage_nodes() {
    let hits = run("chess_char_4_07_a", 2, 4);
    hits.expect("talent", Element, false, NotApplicable, AttackType::None);
    let hits = run("chess_char_4_07_a", 0, 4);
    hits.expect("counter", Element, false, NotApplicable, AttackType::None);
    let hits = run("chess_char_4_07_a", 1, 4);
    hits.expect("skill", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn glady_skill_node_classification() {
    let hits = run("chess_char_5_09_a", 2, 4);
    hits.expect("", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gnosis_skill_node_classification() {
    let hits = run("chess_char_4_09_a", 2, 4);
    hits.expect("", Arts, false, Melee, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpia_skill_node_classification() {
    let hits = run("chess_char_5_10_a", 2, 4);
    hits.expect("", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn christ_skill_node_classification() {
    let hits = run("chess_char_2_09_a", 1, 4);
    hits.expect("", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cammou_skill_node_classification() {
    let hits = run("chess_char_1_09_a", 1, 4);
    hits.expect("", Arts, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn funnel_skill_node_classification() {
    let hits = run("chess_char_1_09_a", 1, 4);
    hits.expect("funnel", Arts, true, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aftershock_skill_node_classification() {
    let hits = run("chess_char_2_14_a", 1, 4);
    hits.expect("aftershock", Phys, false, Ranged, AttackType::Normal);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy2_skill_node_classification() {
    let hits = run("chess_char_2_14_a", 1, 4);
    hits.expect("", Arts, false, Ranged, AttackType::Normal);
}
