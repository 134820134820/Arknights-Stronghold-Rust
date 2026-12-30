use crate::attack_field::{board_spec, build_board, cast, defender, field, op, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, DamagePath, RedeployCost};
use simcore_engine::unit_content::DamageType;

#[derive(Debug, Default)]
struct Hits(Vec<(usize, DamageEvent)>);

fn observe(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut()
        .on_damage_hit
        .on(-1000, false, |b, target, d| {
            b.content_mut()
                .get_or_default::<Hits>()
                .0
                .push((target, d.clone()));
        });
}

fn hits(b: &Battle) -> impl Iterator<Item = &(usize, DamageEvent)> {
    b.content().get::<Hits>().unwrap().0.iter()
}

fn replace(b: &mut Battle, i: usize) {
    b.knock_out(i);
    assert!(b.redeploy_home(i, RedeployCost::Free));
    b.actor_mut(i).set_no_attack(true);
    b.actor_mut(i)
        .put(Buff::new("test:replacement", json!({"atkFlat":50000})));
}

fn wait_shot(b: &mut Battle, i: usize, speed: f64) -> bool {
    for _ in 0..900 {
        let mut found = false;
        b.edit_projectiles(|p| {
            found |= p.source == Some(i) && (speed == 0. || (p.speed - speed).abs() < 1e-6);
            true
        });
        if found {
            return true;
        }
        step(b, 1);
    }
    false
}

fn duel(key: &str, col: i32) -> (Battle, usize) {
    let mut spec = board_spec(vec![defender(6)], key, col, 1);
    spec["enemyOverrides"][key]["stats"]["atk"] = json!(111);
    spec["spawns"].as_array_mut().unwrap().push(json!({
        "time":60,"enemyKey":"enemy_1007_slime","count":1,"interval":1,"routeIndex":0
    }));
    if key == "enemy_9009_acfort" {
        spec["routes"][0]["motion"] = json!("FLY");
        spec["spawns"].as_array_mut().unwrap().push(json!({
            "time":0.15,"enemyKey":"enemy_1005_yokai","count":3,"interval":0.1,"routeIndex":0
        }));
        spec["enemyOverrides"]["enemy_1005_yokai"] = json!({"stats":{"atk":0,"moveSpeed":0.001}});
    }
    let mut b = build_board(spec);
    step(&mut b, 16);
    b.actor_mut(0).set_no_attack(true);
    let i = enemies(&b)[0];
    (b, i)
}

fn detached(d: &DamageEvent, i: usize) -> bool {
    d.source.is_none() && d.killer.is_none() && d.credit == Some(i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cross_shots_keep_credit_but_no_attacker() {
    let mut bad = Vec::new();
    for key in [
        "enemy_1403_gunsho_2",
        "enemy_1404_msnip",
        "enemy_1409_bdguad_2",
    ] {
        let (mut b, i) = duel(key, 11);
        assert!(wait_shot(&mut b, i, 5.), "{key}");
        b.kill_wave_actor(i, None);
        observe(&mut b);
        step(&mut b, 45);
        let mut skills = hits(&b)
            .filter(|(_, d)| d.tags.contains(&"enemyAbility"))
            .peekable();
        assert!(skills.peek().is_some(), "{key}");
        if !skills.all(|(j, d)| *j == 0 && detached(d, i) && d.amount > 0.) {
            bad.push(key);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pursuit_bounces_and_repeats_belong_to_one_deployment() {
    for after_first in [false, true] {
        let mut b = field(vec![op("chess_char_3_16_b", 1, 6)], 8, 2);
        observe(&mut b);
        cast(&mut b);
        assert!(wait_shot(&mut b, 0, 0.));
        let pursuit = |d: &DamageEvent| d.tags.contains(&"archetPursuit");
        if after_first {
            for _ in 0..30 {
                step(&mut b, 1);
                if hits(&b).any(|(_, d)| pursuit(d)) {
                    break;
                }
            }
            assert!(hits(&b).any(|(_, d)| pursuit(d)));
            b.content_mut().get_or_default::<Hits>().0.clear();
        }
        replace(&mut b, 0);
        step(&mut b, 45);
        let arrows: Vec<_> = hits(&b).filter(|(_, d)| pursuit(d)).collect();
        assert!(!arrows.is_empty());
        for (_, d) in arrows {
            assert!(
                detached(d, 0) && d.amount > 0. && d.amount < 50000.,
                "{d:?}"
            );
        }
    }
}

fn first_skill(key: &str, col: i32) -> usize {
    let (mut b, i) = duel(key, col);
    observe(&mut b);
    for n in 1..=1800 {
        step(&mut b, 1);
        if hits(&b).any(|(j, d)| *j == 0 && d.source == Some(i) && d.tags.contains(&"enemyAbility"))
        {
            return n;
        }
    }
    0
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_missiles_keep_credit_but_no_attacker() {
    let mut bad = Vec::new();
    for (key, col) in [
        ("enemy_1040_bombd", 8),
        ("enemy_1516_jakill", 8),
        ("enemy_2003_rockman", 8),
        ("enemy_1183_mlasrt", 11),
        ("enemy_9009_acfort", 9),
        ("enemy_9019_actrpb", 8),
        ("enemy_9020_actrpc", 8),
        ("enemy_10147_nsbomb", 7),
        ("enemy_10123_uareap", 7),
    ] {
        let n = first_skill(key, col);
        if n == 0 {
            bad.push((key, "no cast"));
            continue;
        }
        let (mut b, i) = duel(key, col);
        step(&mut b, n - 1);
        b.absorb_enemy(i);
        assert!(!b.actors()[i].is_alive());
        observe(&mut b);
        step(&mut b, 2);
        let mut skills = hits(&b)
            .filter(|(_, d)| d.tags.contains(&"enemyAbility"))
            .peekable();
        if skills.peek().is_none() {
            bad.push((key, "no hit"));
            continue;
        }
        if !skills.all(|(j, d)| *j == 0 && detached(d, i) && d.amount > 0.) {
            bad.push((key, "source"));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vertical_shell_does_not_follow_a_replacement_out_of_the_blast() {
    let key = "enemy_10123_uareap";
    let n = first_skill(key, 7);
    let (mut b, i) = duel(key, 7);
    step(&mut b, n - 1);
    replace(&mut b, 0);
    b.actor_mut(0).set_position((3., 9.));
    observe(&mut b);
    step(&mut b, 2);
    assert!(!hits(&b).any(|(_, d)| d.credit == Some(i) && d.tags.contains(&"enemyAbility")));
}

fn airborne_shell(units: Vec<serde_json::Value>) -> (Battle, usize) {
    let spec = board_spec(units, "enemy_1007_slime", 14, 1);
    let pack = crate::support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["devices"] = json!([{"active":true,"inRect":true,"key":"trap_196_cnnon","row":9,"col":11,"cannon":{
        "landing":[9,6],"routeEnd":[9,2],"maxHp":20000,"def":0,"res":0,"atk":120,
        "spCost":3,"initSp":0,"spRecovery":1
    }}]);
    let mut b = crate::support::build(&spec, &data).unwrap();
    step(&mut b, 15);
    let i = b
        .actors()
        .iter()
        .position(|a| a.key() == "trap_196_cnnon")
        .unwrap();
    assert!(wait_shot(&mut b, i, 5.));
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cannon_reads_attack_for_each_target_in_the_blast() {
    let (mut b, i) = airborne_shell(vec![defender(6), defender(5)]);
    observe(&mut b);
    b.hooks_mut().on_damage_hit.on(0, false, move |b, _, d| {
        if d.tags.contains(&"saltCannon") {
            b.actor_mut(i).put(Buff::new("test:counter", json!({"atkFlat": -20})));
        }
    });
    step(&mut b, 45);
    let amounts: Vec<_> = hits(&b)
        .filter(|(_, d)| d.tags.contains(&"saltCannon"))
        .map(|(_, d)| d.amount)
        .collect();
    assert_eq!(amounts, [120., 100.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn empty_salt_shell_outlives_the_cannon() {
    let (mut b, i) = airborne_shell(vec![defender(6)]);
    b.kill_wave_actor(i, None);
    observe(&mut b);
    step(&mut b, 45);
    let (_, shell) = hits(&b)
        .find(|(_, d)| d.tags.contains(&"saltCannon"))
        .unwrap();
    assert!(detached(shell, i));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn harpoon_stops_before_the_replacement_can_pull() {
    let mut b = field(vec![op("char_1026_gvial2", 1, 6)], 8, 1);
    let j = enemies(&b)[0];
    cast(&mut b);
    assert!(wait_shot(&mut b, 0, 10.));
    replace(&mut b, 0);
    step(&mut b, 1);
    b.edit_projectiles(|p| {
        assert_ne!((p.source, p.target), (Some(0), Some(j)));
        true
    });
    for _ in 0..15 {
        let before = b.actors()[j].position().0;
        step(&mut b, 1);
        assert!(before - b.actors()[j].position().0 < 0.02);
    }
}

fn ranged(d: &DamageEvent, kind: DamageType) {
    assert_eq!(
        (d.kind, d.path, d.attack_type),
        (kind, DamagePath::Ranged, AttackType::Normal)
    );
}

fn bolt(op_id: &str, skill: usize, speed: f64) {
    let mut b = field(vec![op(op_id, skill, 6)], 8, 1);
    b.actor_mut(0).set_no_attack(true);
    cast(&mut b);
    assert!(wait_shot(&mut b, 0, speed), "{op_id} did not launch");
    replace(&mut b, 0);
    observe(&mut b);
    step(&mut b, 75);
    let events: Vec<_> = hits(&b).filter(|(j, d)| *j != 0 && d.is_skill).collect();
    assert!(!events.is_empty(), "{op_id}");
    for (_, d) in events {
        if op_id == "chess_char_1_17_b" {
            ranged(d, DamageType::Phys);
        }
        assert!(
            detached(d, 0) && d.amount > 0. && d.amount < 20000.,
            "{op_id} {d:?}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy_does_not_borrow_a_replacements_attack() {
    bolt("chess_char_2_14_b", 1, 8.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn meteorite_does_not_borrow_a_replacements_attack() {
    bolt("chess_char_1_17_b", 1, 8.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snhunt_does_not_borrow_a_replacements_attack() {
    bolt("chess_char_2_05_a", 1, 10.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weedy_does_not_borrow_a_replacements_attack() {
    bolt("chess_char_4_05_a", 2, 8.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn podenco_does_not_borrow_a_replacements_attack() {
    bolt("chess_char_2_13_a", 1, 10.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_splash_heals_without_the_new_healer() {
    let mut b = field(
        vec![op("chess_char_3_06_b", 1, 4), defender(5), defender(6)],
        12,
        1,
    );
    for (j, ratio) in [(1, 0.2), (2, 0.4)] {
        let hp = b.actors()[j].max_hp();
        b.actor_mut(j).set_current_hp(hp * ratio);
    }
    cast(&mut b);
    assert!(wait_shot(&mut b, 0, 5.));
    replace(&mut b, 0);
    #[derive(Debug, Default)]
    struct Heals(Vec<Option<usize>>);
    b.hooks_mut()
        .on_heal
        .observe_all(0, false, |b, source, target, _, _| {
            if target == 2 {
                b.content_mut().get_or_default::<Heals>().0.push(source);
            }
        });
    step(&mut b, 12);
    assert_eq!(b.content().get::<Heals>().unwrap().0, [None]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ling_soul_binds_after_the_soul_is_gone() {
    let mut b = field(
        vec![
            op("char_2023_ling", 1, 5),
            crate::summon_field::token("token_10020_ling_soul2", 7),
        ],
        9,
        1,
    );
    let soul = b
        .actors()
        .iter()
        .position(|a| a.key() == "token_10020_ling_soul2")
        .unwrap();
    b.actor_mut(soul).set_no_attack(true);
    cast(&mut b);
    step(&mut b, 14);
    assert!(wait_shot(&mut b, soul, 10.));
    b.knock_out(soul);
    observe(&mut b);
    step(&mut b, 18);
    let (j, d) = hits(&b).find(|(_, d)| d.tags.contains(&"ling:s2")).unwrap();
    assert!(detached(d, soul));
    ranged(d, DamageType::Arts);
    assert!(b.actors()[*j].flag(simcore_engine::engine::Flag::NoMove));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aak_needles_outlive_the_injector() {
    let mut b = field(vec![op("char_225_haak", 1, 6), defender(7)], 9, 1);
    cast(&mut b);
    assert!(wait_shot(&mut b, 0, 20.));
    replace(&mut b, 0);
    observe(&mut b);
    step(&mut b, 8);
    let (_, d) = hits(&b)
        .find(|(_, d)| d.tags.contains(&"haak:stim"))
        .unwrap();
    assert!(detached(d, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn logos_talent_and_execution_keep_their_original_credit() {
    for execute in [true, false] {
        let mut b = field(vec![op("chess_char_6_08_a", 0, 5)], 7, 2);
        if execute {
            let js = enemies(&b);
            b.actor_mut(js[1]).set_position((8., 9.));
            b.gain_skill_points(
                0,
                150.,
                simcore_engine::engine::SpSource::Init,
                simcore_engine::engine::SpGainOptions::IGNORE_LOCK,
            );
            step(&mut b, 45);
            let hp = b.actors()[js[0]].hp();
            b.lose_hp(js[0], hp - 50., None, &[]);
        }
        let (speed, tag) = if execute {
            (3., "logosPerish")
        } else {
            (8., "logosLexicon")
        };
        assert!(wait_shot(&mut b, 0, speed), "{tag}");
        replace(&mut b, 0);
        observe(&mut b);
        step(&mut b, 40);
        let (_, d) = hits(&b).find(|(_, d)| d.tags.contains(&tag)).unwrap();
        assert!(detached(d, 0), "{tag} {d:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crab_shell_must_resolve_its_original_device() {
    for removal in ["none", "crab", "host"] {
        let mut b = field(
            vec![
                op("chess_char_4_15_b", 2, 6),
                crate::summon_field::token("token_10027_ironmn_pile3", 7),
            ],
            10,
            2,
        );
        let device = b
            .actors()
            .iter()
            .position(|a| a.key() == "token_10027_ironmn_pile3")
            .unwrap();
        b.gain_skill_points(
            device,
            150.,
            simcore_engine::engine::SpSource::Init,
            simcore_engine::engine::SpGainOptions::IGNORE_LOCK,
        );
        assert!(wait_shot(&mut b, device, 10.));
        match removal {
            "host" => replace(&mut b, 0),
            "crab" => b.withdraw_token(device),
            _ => {}
        }
        observe(&mut b);
        step(&mut b, 20);
        let shells: Vec<_> = hits(&b)
            .filter(|(_, d)| d.tags.contains(&"summon") && d.is_skill)
            .collect();
        assert_eq!(
            shells.len(),
            if removal == "none" { 2 } else { 0 },
            "{removal}"
        );
        for (_, d) in shells {
            ranged(d, DamageType::Phys);
            assert!(d.amount < 20000. && d.credit == Some(device), "{d:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn morphs_arts_do_not_rebind_to_a_new_caster() {
    let mut b = field(vec![op("char_4152_morphs", 0, 5)], 7, 1);
    assert!(wait_shot(&mut b, 0, 12.));
    replace(&mut b, 0);
    observe(&mut b);
    step(&mut b, 14);
    let (_, d) = hits(&b).find(|(_, d)| d.is_attack()).unwrap();
    assert!(detached(d, 0), "{d:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn veen_bounce_keeps_its_attack() {
    for speed in [0., 6.] {
        let mut b = veen_shot();
        assert!(wait_shot(&mut b, 0, speed));
        replace(&mut b, 0);
        observe(&mut b);
        step(&mut b, 65);
        let (_, d) = hits(&b)
            .find(|(_, d)| d.tags.contains(&"veenBounce"))
            .unwrap_or_else(|| panic!("no bounce, speed={speed}"));
        assert!(detached(d, 0), "{d:?}");
    }
}

fn veen_shot() -> Battle {
    let mut b = field(vec![op("chess_char_4_04_b", 2, 6)], 11, 3);
    let js = enemies(&b);
    step(&mut b, 450);
    for (j, x) in js.into_iter().zip([7., 7.6, 8.4]) {
        b.reposition_enemy(j, (x, 9.));
    }
    cast(&mut b);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantra_chain_keeps_the_original_attack() {
    for speed in [0., 3.2] {
        let mut b = mantra_shot();
        assert!(wait_shot(&mut b, 0, speed));
        replace(&mut b, 0);
        observe(&mut b);
        step(&mut b, 60);
        let (_, d) = hits(&b)
            .find(|(_, d)| d.tags.contains(&"chain"))
            .unwrap_or_else(|| panic!("no chain, speed={speed}"));
        assert!(detached(d, 0) && d.amount < 20000., "{d:?}");
    }
}

fn mantra_shot() -> Battle {
    let mut b = field(vec![op("chess_char_6_09_b", 1, 6)], 8, 2);
    let js = enemies(&b);
    b.reposition_enemy(js[1], (8., 10.2));
    cast(&mut b);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantra_overflow_reads_live_attack() {
    let mut b = overflow();
    b.actor_mut(0)
        .put(Buff::new("test:overflow", json!({"atkFlat":50000})));
    observe(&mut b);
    step(&mut b, 28);
    let (_, d) = hits(&b)
        .find(|(_, d)| d.tags.contains(&"mantraOverflow"))
        .unwrap();
    assert!(d.amount > 5000., "{d:?}");
}

fn overflow() -> Battle {
    let mut b = field(vec![op("chess_char_6_09_b", 2, 6)], 8, 2);
    let js = enemies(&b);
    b.reposition_enemy(js[1], (8., 10.2));
    cast(&mut b);
    step(&mut b, 60);
    for _ in 0..6 {
        b.status(0, js[0], simcore_model::combat::Status::Palsy, 30.);
    }
    assert!(wait_shot(&mut b, 0, 3.2));
    b
}
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantra_overflow_requires_the_original_source() {
    let mut b = overflow();
    replace(&mut b, 0);
    observe(&mut b);
    step(&mut b, 28);
    assert!(!hits(&b).any(|(_, d)| d.tags.contains(&"mantraOverflow")));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn radian_relay_reads_the_towers_live_attack() {
    let mut b = relay();
    b.actor_mut(2)
        .put(Buff::new("test:tower", json!({"atkFlat":50000})));
    observe(&mut b);
    step(&mut b, 4);
    let (_, d) = hits(&b)
        .find(|(_, d)| d.tags.contains(&"radian:link"))
        .unwrap();
    assert!(d.amount > 20000., "{d:?}");
}

fn relay() -> Battle {
    let tower = |col| crate::summon_field::token("token_10053_radian_tower3", col);
    let mut b = field(vec![op("char_4195_radian", 2, 2), tower(6), tower(4)], 9, 1);
    assert!(wait_shot(&mut b, 2, 50.));
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn radian_relay_needs_its_emitting_tower() {
    let mut b = relay();
    b.withdraw_token(2);
    observe(&mut b);
    step(&mut b, 4);
    assert!(!hits(&b).any(|(_, d)| d.tags.contains(&"radian:link")));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_bird_needs_the_originating_deployment() {
    let mut b = field(vec![op("chess_char_5_08_b", 2, 6)], 9, 1);
    let j = enemies(&b)[0];
    cast(&mut b);
    for _ in 0..90 {
        if b.actors()[0].active {
            break;
        }
        step(&mut b, 1);
    }
    b.reposition_enemy(j, (8., 10.));
    b.interrupt_attack(0);
    assert!(b.force_attack(0, Some(&[j]), false));
    assert!(wait_shot(&mut b, 0, 10.));
    replace(&mut b, 0);
    observe(&mut b);
    step(&mut b, 11);
    assert!(!hits(&b).any(|(_, d)| d.is_attack() && d.credit == Some(0)));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn veen_loses_marks_with_their_talent() {
    let mut b = veen_shot();
    let marked = |b: &Battle| {
        b.actors()
            .iter()
            .any(|a| a.buffs().iter().any(|v| v.key == "veen:war:1"))
    };
    for _ in 0..120 {
        if marked(&b) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(marked(&b));
    replace(&mut b, 0);
    assert!(!marked(&b));
    observe(&mut b);
    step(&mut b, 40);
    assert!(!hits(&b).any(|(_, d)| d.tags.contains(&"veenWar")));
}

fn returning_bolt(id: &str, skill: usize) -> Battle {
    let mut b = field(vec![op(id, skill, 6)], 8, 2);
    let js = enemies(&b);
    let (x, y) = b.actors()[js[0]].position();
    b.actor_mut(js[1]).set_position((x, y + 1.6));
    cast(&mut b);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn boomerang_outward_hits_keep_the_original_cast() {
    for id in ["chess_char_3_15_b", "char_4138_narant"] {
        for speed in [0., 6.] {
            let mut b = returning_bolt(id, 0);
            #[derive(Debug)]
            struct Released;
            b.hooks_mut().on_attack.on(1, false, |b, i, _, skill, _| {
                if i == 0 && skill {
                    b.content_mut().insert(Released);
                }
            });
            if speed == 0. {
                for _ in 0..160 {
                    if b.content().get::<Released>().is_some() {
                        break;
                    }
                    step(&mut b, 1);
                }
                assert!(b.content().get::<Released>().is_some(), "{id}");
            }
            assert!(wait_shot(&mut b, 0, speed), "{id} {speed}");
            replace(&mut b, 0);
            observe(&mut b);
            step(&mut b, 55);
            let landed: Vec<_> = hits(&b)
                .filter(|(_, d)| d.credit == Some(0) && d.is_attack())
                .collect();
            assert!(
                landed.len() >= if speed == 0. { 2 } else { 1 },
                "{id} {speed} {landed:?}"
            );
            assert!(
                landed
                    .iter()
                    .all(|(_, d)| detached(d, 0) && d.amount < 20000.),
                "{id} {speed} {landed:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn brigid_cut_cannot_resume_from_a_new_source() {
    let mut b = returning_bolt("chess_char_3_15_b", 1);
    let active = |b: &Battle| {
        b.actors()
            .iter()
            .any(|a| a.buffs().iter().any(|v| v.key.starts_with("brigid:cut")))
    };
    for _ in 0..160 {
        if active(&b) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(active(&b));
    replace(&mut b, 0);
    observe(&mut b);
    step(&mut b, 60);
    assert!(!hits(&b).any(|(_, d)| d.tags.contains(&"brigid:cut")));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn narant_return_cannot_strike_for_a_replacement() {
    for removed in [false, true] {
        let mut b = returning_bolt("char_4138_narant", 1);
        let js = enemies(&b);
        b.reposition_enemy(js[1], (11., 11.));
        assert!(wait_shot(&mut b, 0, 3.75));
        let mut at = None;
        b.edit_projectiles(|p| {
            if p.source == Some(0) && (p.speed - 3.75).abs() < 1e-6 {
                at = Some((p.x, p.y));
            }
            true
        });
        b.reposition_enemy(js[1], at.unwrap());
        if removed {
            replace(&mut b, 0);
        }
        observe(&mut b);
        step(&mut b, 2);
        let (_, hit) = hits(&b)
            .find(|(j, d)| *j == js[1] && d.tags.contains(&"narant:comeback"))
            .unwrap();
        assert_eq!(hit.source, (!removed).then_some(0));
        assert_eq!(hit.credit, Some(0));
        assert!(hit.amount < 20000., "{hit:?}");
    }
}
