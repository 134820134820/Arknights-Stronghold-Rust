use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::{DamageType, Status};

pub(super) fn field(key: &str) -> Value {
    let hidden = key.ends_with("_2");
    json!({
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":267030, "modeId":"mode_training_2",
        "kind":if hidden {"hidden"} else {"boss"}, "round":if hidden {15} else {14},
        "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":996000,"poolHp":996000},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[{"uid":1,"kind":"chess","chessId":"chess_char_1_10_a","row":3,"col":9,"dir":"RIGHT","items":[]}]}],
        "spawns":[{"enemyKey":key,"tag":"boss","routeIndex":0,"time":0,"count":1}],
        "routes":[{"motion":"WALK","start":[3,10],"end":[3,10],"steps":[{"t":"wait","s":999}]}]
    })
}

#[derive(Debug, Default)]
struct Hits(Vec<(i32, usize, bool)>);

pub(super) fn build(spec: &Value) -> Battle {
    let p = support::pack();
    let mut data = p.resolve(spec).unwrap();
    data["effect"] = p.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    for i in 0..spec["players"][0]["units"].as_array().unwrap().len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat":1e9,"atkMul":0}));
        tank.persist = true;
        b.actor_mut(i).put(tank);
    }
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        if !b.actors()[j].is_enemy() {
            let f = (b.time() * 30.).round() as i32;
            b.content_mut()
                .get_or_default::<Hits>()
                .0
                .push((f, j, d.is_attack()));
        }
    });
    b
}

fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

fn hits(b: &Battle) -> Vec<i32> {
    b.content()
        .get::<Hits>()
        .into_iter()
        .flat_map(|h| &h.0)
        .filter_map(|&(f, j, attack)| (j == 0 && attack).then_some(f))
        .collect()
}

const SPIDERS: [&str; 2] = ["enemy_9035_acspider", "enemy_9035_acspider_2"];

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_waits_for_attack_event_before_damage_and_poison() {
    for key in SPIDERS {
        let mut b = build(&field(key));
        let poisoned = |b: &Battle| b.actors()[0].buffs().iter().any(|v| v.key == "reg:poison");
        step(&mut b, 17);
        assert!(hits(&b).is_empty() && !poisoned(&b), "{key} {:?}", hits(&b));
        step(&mut b, 13);
        assert_eq!(hits(&b).len(), 1, "{key}");
        assert_eq!(poisoned(&b), key.ends_with("_2"), "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_attacks_every_76_frames() {
    for key in SPIDERS {
        let mut b = build(&field(key));
        step(&mut b, 200);
        let frames = hits(&b);
        assert_eq!(frames.len(), 3, "{key} {frames:?}");
        assert!(
            frames.windows(2).all(|w| w[1] - w[0] == 76),
            "{key} {frames:?}"
        );
    }
}

/// Leader fights run at 0.05 s a frame, and clips and intervals round to those frames.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leader_fights_run_on_twentieths_of_a_second() {
    let times = |spec: &Value| {
        let mut b = build(spec);
        b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
            if j == 0 && d.is_attack() {
                let ms = (b.time() * 1000.).round() as i32;
                b.content_mut().get_or_default::<Times>().0.push(ms);
            }
        });
        let frame = b.frame();
        step(&mut b, frame.wait(12.) as usize);
        assert!((b.time() - 12.).abs() < 1e-3);
        (frame.seconds, b.content().get::<Times>().unwrap().0.clone())
    };
    for (key, tutorial, leader) in [
        ("enemy_9035_acspider", [667, 3200, 5733, 8267, 10800].as_slice(), [700, 3250, 5800, 8350, 10900].as_slice()),
        // Its first hit lands 0.8 s after it enters, the next 3.5 s and a frame later.
        ("enemy_1521_dslily", &[800, 4333, 7867, 11400], &[800, 4350, 7900, 11450]),
    ] {
        let mut spec = field(key);
        assert_eq!(times(&spec), (1. / 30., tutorial.to_vec()), "{key} in 入门协议");
        spec["modeId"] = json!("mode_single_20");
        assert_eq!(times(&spec), (0.05, leader.to_vec()), "{key}");
    }
}

#[derive(Debug, Default)]
struct Times(Vec<i32>);

const WEB: &str = "enemy_9036_acweb";

fn first_web(b: &Battle) -> Option<usize> {
    b.actors().iter().position(|a| a.key() == WEB)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_net_replaces_attack_and_recharges_after_recovery() {
    for key in SPIDERS {
        let mut b = build(&field(key));
        let mut frames = Vec::new();
        let mut count = 0;
        for frame in 1..=1500 {
            step(&mut b, 1);
            let n = b.actors().iter().filter(|a| a.key() == WEB).count();
            if n > count {
                frames.push(frame);
                count = n;
            }
        }
        // At one tile's range. The skill takes 63 frames then recharges for
        // 750 frames, so the next eligible attack turn is 11 cycles of 76 later.
        assert_eq!(frames, [492, 492 + 11 * 76], "{key}");
        assert!(hits(&b).contains(&(532 + 20)), "{key} {:?}", hits(&b));
        assert!(
            !hits(&b).iter().any(|&f| (456..519).contains(&f)),
            "{key} {:?}",
            hits(&b)
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_web_still_binds_at_host_tile_on_next_tick() {
    for key in SPIDERS {
        let mut b = build(&field(key));
        for _ in 0..520 {
            step(&mut b, 1);
            if first_web(&b).is_some() {
                break;
            }
        }
        let j = first_web(&b).unwrap();
        assert_eq!(b.actors()[0].position(), b.actors()[j].position());
        let bound = |b: &Battle| {
            b.actors()[0]
                .buffs()
                .iter()
                .any(|v| v.key.starts_with("reg:bind:"))
        };
        assert!(!bound(&b));
        step(&mut b, 1);
        assert!(bound(&b));
    }
}

fn enemy_index(b: &Battle, key: &str) -> usize {
    b.actors()
        .iter()
        .position(|a| a.key() == key)
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn guard_field(key: &str) -> (Battle, usize) {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid":1,"kind":"chess","chessId":"chess_char_1_10_a","row":9,"col":9,"dir":"RIGHT","items":["chess_item_6_06_e_a"],"skillIndex":1,"potential":6,"cultivate":3}]);
    spec["spawns"] = json!([{"time":0,"enemyKey":key,"count":1,"interval":1,"routeIndex":0}]);
    let mut b = build(&spec);
    step(&mut b, 1);
    let i = enemy_index(&b, key);
    b.actor_mut(i).set_position((9., 9.));
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn attract_immunity_rejects_the_status_on_all_affected_keys() {
    for key in [
        "enemy_1521_dslily",
        "enemy_2124_dyjsfg",
        "enemy_9013_acstmk",
        "enemy_9013_acstmk_2",
        "enemy_9016_acstmr",
        "enemy_9027_acfnca",
        "enemy_9029_acfnc",
        "enemy_9029_acfnc_2",
        "enemy_9032_aclionk",
        "enemy_9033_acdeer",
        "enemy_9035_acspider",
        "enemy_9035_acspider_2",
        "enemy_9036_acweb",
        "enemy_9038_achest",
        "enemy_10196_ubba",
    ] {
        let (mut b, i) = guard_field(key);
        assert!(!b.status(0, i, Status::Attract, 3.), "{key}");
    }
}

fn attracted(b: &Battle, i: usize) -> bool {
    b.actors()[i].buffs().iter().any(|v| v.status_key() == "attract")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn guard_system_keeps_immune_enemy_blocked() {
    let (mut b, i) = guard_field("enemy_10196_ubba");
    step(&mut b, 819);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    for frame in 821..=911 {
        step(&mut b, 1);
        assert!(!attracted(&b, i), "frame {frame}");
        assert_eq!(b.actors()[i].blocker(), Some(0), "frame {frame}");
        assert!(
            b.actors()[0]
                .buffs()
                .iter()
                .any(|v| v.key == "item:chess_item_6_06_e_a:cell"),
            "frame {frame}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn guard_system_still_attracts_susceptible_enemy_for_90_frames() {
    let (mut b, i) = guard_field("enemy_1000_gopro_2");
    step(&mut b, 819);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    for frame in 821..911 {
        step(&mut b, 1);
        assert!(attracted(&b, i), "frame {frame}");
        assert_eq!(b.actors()[i].blocker(), None, "frame {frame}");
    }
    step(&mut b, 1);
    assert!(!attracted(&b, i));
    // The operator takes hold again on its next search, at most three frames later.
    step(&mut b, 2);
    assert_eq!(b.actors()[i].blocker(), Some(0));
}

const HELMS: [&str; 2] = ["enemy_9013_acstmk", "enemy_9013_acstmk_2"];

// Revive occupies 133 animation frames plus the engine's attack-state exit.
const REVIVE_TURN: i32 = 133 + 2;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_helm_opens_with_revive_instead_of_an_attack() {
    let mut b = build(&field(HELMS[1]));
    step(&mut b, 300);
    assert_eq!(hits(&b), [REVIVE_TURN + 24, REVIVE_TURN + 121 + 24]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ordinary_helm_still_opens_with_drones() {
    let mut b = build(&field(HELMS[0]));
    assert_eq!(summon_frames(&mut b, "enemy_1005_yokai", 160), [66]);
    assert_eq!(hits(&b), [145]);
}

fn summon_frames(b: &mut Battle, key: &str, end: i32) -> Vec<i32> {
    let mut frames = Vec::new();
    for f in 1..=end {
        let before = b.actors().len();
        step(b, 1);
        if b.actors()[before..].iter().any(|a| a.key() == key) {
            frames.push(f);
        }
    }
    frames
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn helm_drones_replace_an_attack_and_wait_for_skill_3_event() {
    for key in HELMS {
        let mut b = build(&field(key));
        let frames = summon_frames(&mut b, "enemy_1005_yokai", 2200);
        // Skill 2 has a 0 / 10 s initial cooldown, checked on 121-frame attack turns.
        // Skill 3 releases at +65 and ends at +115, followed by 1500 frames of cooldown.
        let turn = if key.ends_with("_2") {
            REVIVE_TURN + 2 * 121
        } else {
            0
        };
        assert_eq!(frames, [1 + turn + 65, 1 + turn + 14 * 121 + 65], "{key}");
        assert!(!hits(&b).contains(&(turn + 23)), "{key} {:?}", hits(&b));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn helm_shell_keeps_its_separate_windup() {
    for key in HELMS {
        let mut b = build(&field(key));
        assert_eq!(
            summon_frames(&mut b, "enemy_9016_acstmr", 700),
            [1 + if key.ends_with("_2") {
                REVIVE_TURN + 4 * 121
            } else {
                5 * 121
            } + 38],
            "{key}"
        );
    }
}

// The leader stands on column 10 and aims at column 9. The shell leaves the muzzle behind it, 2.31 columns and 2.09 rows
// from its mark, at 0.45 tiles a second; it goes off where it falls, ten times a second apart.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn helm_shell_flies_from_the_muzzle_and_goes_off_on_its_mark() {
    for key in HELMS {
        let mut b = build(&field(key));
        let launched = summon_frames(&mut b, "enemy_9016_acstmr", 700)[0];
        let shell = b.actors().iter().position(|a| a.key() == "enemy_9016_acstmr").unwrap();
        let (x, y) = b.actors()[shell].position();
        let flown = f64::from(700 - launched) / 30. * 0.45;
        let left = (x - 9.).hypot(y - 3.);
        assert!((left + flown - 2.31_f64.hypot(2.09)).abs() < 0.04, "{key} {left} {flown}");
        step(&mut b, 550);
        let blasts: Vec<i32> = b.content().get::<Hits>().unwrap().0.iter()
            .filter_map(|&(f, j, attack)| (j == 0 && !attack && f > launched).then_some(f)).collect();
        assert_eq!(blasts.len(), 10, "{key} {blasts:?}");
        assert!((blasts[0] - launched - 208).abs() <= 2, "{key} {launched} {blasts:?}");
        assert!(blasts.windows(2).all(|w| w[1] - w[0] == 30), "{key} {blasts:?}");
        assert!(!b.actors()[shell].is_alive());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn helm_drones_use_solo_and_coop_branch_starts() {
    for (wave, row, hidden) in [
        ("act3autochess_h07_01_s", 5., false),
        ("act3autochess_h07_01", 6., false),
        ("act3autochess_h08_01_s", 5., true),
        ("act3autochess_h08_01", 5., true),
    ] {
        let mut spec = field(HELMS[hidden as usize]);
        spec["waveId"] = json!(wave);
        spec["rect"]["r1"] = json!(8);
        let mut b = build(&spec);
        let f = if hidden {
            1 + REVIVE_TURN + 2 * 121 + 65
        } else {
            66
        };
        assert_eq!(summon_frames(&mut b, "enemy_1005_yokai", f), [f], "{wave}");
        let (x, y) = b.actors()[enemy_index(&b, "enemy_1005_yokai")].position();
        assert!(
            (y - row).abs() < 0.1 && (x - 10.).abs() < 0.1,
            "{wave} {x} {y}"
        );
    }
}

// First stun (post-step frame) or damage on the other defender (callback
// frame), followed by the interval between attacks for that enemy.
// The two band enemies have separate cooldowns while blocked.
const CHARGED: [(&str, i32, i32); 8] = [
    ("enemy_1045_hammer", 242, 106),
    ("enemy_1045_hammer_2", 242, 106),
    ("enemy_1160_hvyslr", 340, 106),
    ("enemy_1160_hvyslr_2", 340, 106),
    ("enemy_1376_ltndru", 137, 55),
    ("enemy_1376_ltndru_2", 137, 55),
    ("enemy_1373_ltnhor", 206, 91),
    ("enemy_1373_ltnhor_2", 206, 91),
];

fn first_enhanced(key: &str, silence: Option<(usize, usize)>) -> i32 {
    let mut spec = field(key);
    spec["spawns"][0].as_object_mut().unwrap().remove("tag");
    spec["routes"][0]["start"] = json!([3, 9]);
    spec["routes"][0]["end"] = json!([3, 15]);
    let mut other = spec["players"][0]["units"][0].clone();
    other["uid"] = json!(2);
    other["col"] = json!(8);
    spec["players"][0]["units"]
        .as_array_mut()
        .unwrap()
        .push(other);
    let mut b = build(&spec);
    step(&mut b, 1);
    let i = enemy_index(&b, key);
    let mut hold = Buff::new("test:hold", Value::Null);
    hold.persist = true;
    hold.flags = json!({"noMove":true});
    b.actor_mut(i).put(hold);
    for frame in 1..600 {
        if let Some((start, len)) = silence
            && frame == start
        {
            assert!(b.status(0, i, Status::Silence, len as f64 / 30.), "{key}");
        }
        step(&mut b, 1);
        if key.contains("hammer") || key.contains("hvyslr") {
            if b.actors()[0].buffs().iter().any(|v| v.key == "stun") {
                return frame as i32 + 1;
            }
        } else if let Some(&(hit, _, _)) = b
            .content()
            .get::<Hits>()
            .and_then(|h| h.0.iter().find(|&&(_, j, _)| j == 1))
        {
            return hit;
        }
    }
    panic!("no enhanced attack from {key}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn charged_strikes_count_a_normal_attack_during_silence() {
    for (key, first, _) in CHARGED {
        assert_eq!(first_enhanced(key, Some((3, 60))), first, "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn charged_strikes_keep_the_unsilenced_cadence() {
    for (key, first, _) in CHARGED {
        assert_eq!(first_enhanced(key, None), first, "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn charged_strikes_hold_full_charge_until_an_unsilenced_turn() {
    for (key, first, period) in CHARGED {
        assert_eq!(
            first_enhanced(key, Some((3, first as usize))),
            first + period,
            "{key}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn charged_strikes_check_silence_at_selection() {
    for (key, first, period) in CHARGED {
        // Silence applied 10 ticks before the hit is too late to cancel a chosen skill.
        assert_eq!(
            first_enhanced(key, Some((first as usize - 10, 20))),
            first,
            "{key}"
        );
        // Silence that expires during the windup cannot upgrade a normal attack.
        assert_eq!(
            first_enhanced(key, Some((first as usize - 40, 30))),
            first + period,
            "{key}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_charged_drummer_drums_with_nobody_in_its_attack_range() {
    for key in ["enemy_1376_ltndru", "enemy_1376_ltndru_2"] {
        let mut spec = field(key);
        spec["spawns"][0].as_object_mut().unwrap().remove("tag");
        spec["routes"][0]["end"] = json!([3, 15]);
        let mut far = spec["players"][0]["units"][0].clone();
        far["uid"] = json!(2);
        far["col"] = json!(8);
        spec["players"][0]["units"].as_array_mut().unwrap().push(far);
        let mut b = build(&spec);
        step(&mut b, 1);
        let drummer = enemy_index(&b, key);
        let mut hold = Buff::new("test:hold", Value::Null);
        hold.persist = true;
        hold.flags = json!({"noMove":true});
        b.actor_mut(drummer).put(hold);
        let struck = |b: &Battle, unit: usize| -> Vec<i32> {
            let hits = b.content().get::<Hits>().map_or(vec![], |h| h.0.clone());
            hits.iter().filter(|h| h.1 == unit).map(|h| h.0).collect()
        };
        for _ in 0..300 {
            if struck(&b, 0).len() < 2 {
                step(&mut b, 1);
            }
        }
        b.knock_out(0);
        let second = *struck(&b, 0).get(1).expect(key);
        step(&mut b, 200);
        let beats = struck(&b, 1);
        assert_eq!(beats.len(), 1, "{key} {beats:?}");
        assert!((beats[0] - second - 55 - 3).abs() <= 1, "{key} {second} {beats:?}");
    }
}

const DEER: &str = "enemy_9033_acdeer";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_sweep_waits_for_attack_event_before_traversing_rows() {
    let mut b = build(&field(DEER));
    step(&mut b, 430);
    // Attack's event at 30, then two tiles at 5 tiles/s from row 5.
    assert_eq!(hits(&b), [42, 223, 404]);
    for row in [5, 4] {
        let mut spec = field(DEER);
        spec["players"][0]["units"][0]["row"] = json!(row);
        let mut b = build(&spec);
        step(&mut b, 60);
        // The origin is emitted by the first projectile update. The clip
        // sets the earliest possible frame.
        if row == 5 {
            assert!(matches!(hits(&b).as_slice(), [30..=31]));
        } else {
            assert_eq!(hits(&b), [36]);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_locks_the_column_at_release() {
    let mut b = build(&field(DEER));
    step(&mut b, 5);
    b.actor_mut(0).set_position((8., 3.));
    step(&mut b, 45);
    assert_eq!(hits(&b), [42]);
    step(&mut b, 166);
    b.actor_mut(0).set_position((9., 3.));
    step(&mut b, 44);
    assert_eq!(hits(&b), [42]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_keeps_six_frames_per_row_and_lasso_turn() {
    let mut spec = field(DEER);
    let mut other = spec["players"][0]["units"][0].clone();
    other["uid"] = json!(2);
    other["row"] = json!(2);
    spec["players"][0]["units"]
        .as_array_mut()
        .unwrap()
        .push(other);
    let mut b = build(&spec);
    step(&mut b, 90);
    let h = &b.content().get::<Hits>().unwrap().0;
    assert_eq!((h[0].1, h[1].1, h[1].0 - h[0].0), (0, 1, 6));
    let lasso = |b: &Battle| {
        b.actors()[..2]
            .iter()
            .any(|a| a.buffs().iter().any(|v| v.key == "boss:surge"))
    };
    step(&mut b, 1178);
    assert!(!lasso(&b));
    step(&mut b, 30);
    assert!(!lasso(&b));
    step(&mut b, 1);
    assert!(lasso(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_helm_does_not_need_a_target_to_begin_revive() {
    let mut b = build(&field(HELMS[1]));
    let mut hide = Buff::new("test:hide", Value::Null);
    hide.persist = true;
    hide.flags = json!({"untargetable":true});
    b.actor_mut(0).put(hide);
    step(&mut b, 90);
    assert!(!b.enemy_can_target(enemy_index(&b, HELMS[1]), 0, true));
    b.actor_mut(0).remove("test:hide");
    step(&mut b, 100);
    assert_eq!(hits(&b), [REVIVE_TURN + 24]);
}

fn spider_with_summon(key: &str) -> (Battle, usize) {
    use simcore_engine::engine::SummonPlacement;
    let spec = field(key);
    let data = crate::resolve(&spec);
    let mut token = simcore_units::from_data(&data["unit"]["units"][0][0], "full").unwrap();
    token.id = "test:net-target".into();
    token.profession = "TOKEN".into();
    let mut b = build(&spec);
    step(&mut b, 410);
    let j = b
        .spawn_token(
            std::rc::Rc::new(token),
            json!("test:net-target"),
            Some(0),
            (3, 8),
            SummonPlacement::Mobile { x: 8., y: 3. },
        )
        .unwrap();
    step(&mut b, 30);
    assert!(b.actors()[j].is_summon() && b.enemy_can_target(enemy_index(&b, key), j, true));
    (b, j)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_net_skips_summon_when_picking_hosts() {
    for key in SPIDERS {
        let (mut b, j) = spider_with_summon(key);
        step(&mut b, 70);
        assert_eq!(
            b.actors().iter().filter(|a| a.key() == WEB).count(),
            1,
            "{key}"
        );
        assert!(
            !b.actors()[j]
                .buffs()
                .iter()
                .any(|v| v.key.starts_with("reg:bind:"))
        );
        assert!(
            b.actors()[0]
                .buffs()
                .iter()
                .any(|v| v.key.starts_with("reg:bind:"))
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_net_cannot_take_the_turn_for_a_summon_alone() {
    for key in SPIDERS {
        let (mut b, j) = spider_with_summon(key);
        let mut hide = Buff::new("test:hide", Value::Null);
        hide.persist = true;
        hide.flags = json!({"untargetable":true});
        b.actor_mut(0).put(hide);
        step(&mut b, 75);
        assert!(first_web(&b).is_none(), "{key}");
        // A normal shot still targets the summon on the same turn.
        assert!(
            b.content()
                .get::<Hits>()
                .unwrap()
                .0
                .iter()
                .any(|&(f, t, atk)| f >= 450 && t == j && atk),
            "{key}"
        );
        b.actor_mut(0).remove("test:hide");
        step(&mut b, 60);
        assert!(first_web(&b).is_some(), "{key}");
    }
}

#[derive(Default, Debug)]
struct RainHits(Vec<i32>);

fn rain_field(key: &str) -> Battle {
    let mut b = build(&field(key));
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        if j == 0 && d.is_skill {
            let frame = (b.time() * 30.).round() as i32;
            b.content_mut().get_or_default::<RainHits>().0.push(frame);
        }
    });
    b
}

fn acid_on(b: &Battle) -> bool {
    b.actors()[0].buffs().iter().any(|v| v.key == "reg:acid")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_rain_slows_on_cast_and_waits_one_period_for_damage() {
    let mut b = rain_field(SPIDERS[1]);
    step(&mut b, 760);
    assert!(!acid_on(&b));
    let before = b.actors()[0].interval();
    step(&mut b, 1);
    assert!(acid_on(&b));
    assert!(b.actors()[0].interval() > before);
    step(&mut b, 14);
    assert!(b.content().get::<RainHits>().is_none());
    step(&mut b, 16);
    assert_eq!(b.content().get::<RainHits>().unwrap().0, [775, 790]);
    assert!(!hits(&b).contains(&780));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_rain_recharges_after_the_clip_and_alternates_sides() {
    let mut b = rain_field(SPIDERS[1]);
    step(&mut b, 1509);
    assert!(acid_on(&b));
    step(&mut b, 4);
    assert!(!acid_on(&b));
    b.actor_mut(0).set_position((11., 3.));
    // The 55-frame clip and 900-frame CD make the next eligible turn
    // 13 attack cycles after the first, on the other side.
    step(&mut b, 1748 - 1513);
    assert!(!acid_on(&b));
    step(&mut b, 1);
    assert!(acid_on(&b));
    step(&mut b, 15);
    assert_eq!(b.content().get::<RainHits>().unwrap().0.last(), Some(&1763));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ordinary_spider_keeps_attacking_without_acid_rain() {
    let mut b = rain_field(SPIDERS[0]);
    step(&mut b, 810);
    assert!(!acid_on(&b));
    assert!(b.content().get::<RainHits>().is_none());
    assert!(hits(&b).contains(&780));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_rain_starts_a_new_damage_period_for_late_entrants() {
    let mut b = rain_field(SPIDERS[1]);
    step(&mut b, 750);
    b.actor_mut(0).set_position((11., 3.));
    step(&mut b, 16);
    assert_eq!(b.actors()[0].tile().1, 11);
    assert!(!acid_on(&b));
    b.actor_mut(0).set_position((9., 3.));
    step(&mut b, 1);
    assert!(acid_on(&b));
    step(&mut b, 15);
    assert_eq!(b.content().get::<RainHits>().unwrap().0, [781]);
    let i = enemy_index(&b, SPIDERS[1]);
    b.kill_wave_actor(i, None);
    assert!(!acid_on(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn frost_halves_speed_after_flat_bonuses() {
    for flat in [0, 30, -10] {
        let mut b = build(&field("enemy_1042_frostd"));
        b.actor_mut(0)
            .put(Buff::new("test:speed", json!({"aspd":flat})));
        let outside = b.actors()[0].interval();
        step(&mut b, 40);
        let inside = b.actors()[0].interval();
        b.actor_mut(0).set_position((2., 3.));
        step(&mut b, 40);
        assert_eq!(b.actors()[0].interval(), outside);
        assert!(
            (inside - outside * 2.).abs() < 1e-6,
            "{flat}: {outside} -> {inside}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shadow_needs_any_nearby_guard_regardless_of_order() {
    const BLADE: &str = "enemy_1175_dushdo_2";
    for guard in ["enemy_1174_duholy", "enemy_1174_duholy_2"] {
        for (distances, frames) in [
            ([2.5, 2.5], 63),
            ([0.8, 2.5], 24),
            ([2.5, 0.8], 24),
            ([0.8, 0.8], 24),
        ] {
            let mut spec = field(BLADE);
            spec["routes"][0]["end"] = json!([3, 0]);
            spec["spawns"]
                .as_array_mut()
                .unwrap()
                .push(json!({"enemyKey":guard,"routeIndex":0,"time":0,"count":2,"interval":0}));
            let mut b = build(&spec);
            step(&mut b, 4); // blade, then both guards at 0.05 and 0.10 s
            let i = enemy_index(&b, BLADE);
            let (x, y) = b.actors()[i].position();
            let guards: Vec<_> = b
                .actors()
                .iter()
                .enumerate()
                .filter(|(_, a)| a.key() == guard)
                .map(|(j, _)| j)
                .collect();
            assert_eq!(guards.len(), 2);
            for (j, d) in guards.into_iter().zip(distances) {
                b.actor_mut(j).set_position((x, y - d));
            }
            step(&mut b, 45);
            assert!(b.actors()[i].is_alive());
            assert_eq!(
                (30. * b.actors()[i].interval()).round() as i32,
                frames,
                "{guard} {distances:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mech_armor_only_protects_across_a_live_plate() {
        use simcore_model::combat::DamageType;
    for key in ["enemy_9029_acfnc_2", "enemy_9029_acfnc"] {
        let mut b = build(&field(key));
        step(&mut b, 2);
        let i = enemy_index(&b, key);
        if key == "enemy_9029_acfnc" {
            b.set_match_pool_hp(400000.).unwrap();
            step(&mut b, 2);
            // Normal armor checks HP every 0.5 s. Crossing the threshold between checks
            // delays the plates until the next check.
            assert!(!b.actors().iter().any(|a| a.key() == "enemy_9027_acfnca"));
            step(&mut b, 13 + 75);
        }
        let j = enemy_index(&b, "enemy_9027_acfnca");
        assert_eq!(b.actors()[j].position().0, 8.);
        let hit =
            |b: &mut Battle| b.deal_damage(i, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
        b.actor_mut(0).set_position((10., 3.));
        let full = hit(&mut b);
        assert!(full > 0.);
        b.actor_mut(0).set_position((7., 3.));
        assert_eq!(hit(&mut b), full / 2.);
        b.actor_mut(j).set_position((3., 4.));
        assert_eq!(hit(&mut b), full, "{key} plate passed attacker");
        b.actor_mut(0).set_position((13., 3.));
        assert_eq!(hit(&mut b), full / 2.);
        b.actor_mut(0).set_position((11., 3.));
        assert_eq!(hit(&mut b), full);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wolf_guard_filters_damage_types() {
        use simcore_model::combat::DamageType;
    let key = "enemy_1535_wlfmster";
    let mut spec = crate::base_spec();
    spec["spawns"] = json!([{"enemyKey":key,"time":0,"count":1,"routeIndex":0}]);
    let mut b = build(&spec);
    step(&mut b, 15);
    let i = enemy_index(&b, key);
    for (kind, amount) in [
        (DamageType::Phys, 35.),
        (DamageType::Arts, 280.),
        (DamageType::True, 1000.),
    ] {
        let dealt = b.deal_damage(i, crate::support::ordinary_damage(None, kind, 1000.));
        assert!(
            (dealt - amount).abs() < 1e-6,
            "{kind:?} dealt {dealt}, expected {amount}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_delays_block_stomp_not_passive_pulses() {
    let key = "enemy_2124_dyjsfg";
    let mut b = build(&field(key));
    b.actor_mut(0)
        .put(Buff::new("test:block", json!({"blockCnt":3})));
    step(&mut b, 90);
    let i = enemy_index(&b, key);
    assert_eq!(b.actors()[i].blocker(), None);
    b.actor_mut(i).set_position((9., 3.));
    step(&mut b, 72);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    let frames: Vec<_> = b
        .content()
        .get::<Hits>()
        .unwrap()
        .0
        .iter()
        .filter(|h| h.1 == 0)
        .map(|h| h.0)
        .collect();
    assert_eq!(frames, [74, 124, 149]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_stomps_again_on_every_new_block() {
    let run = |held: usize| {
        let key = "enemy_2124_dyjsfg";
        let mut b = build(&field(key));
        b.actor_mut(0)
            .put(Buff::new("test:block", json!({"blockCnt":3})));
        step(&mut b, 90);
        let i = enemy_index(&b, key);
        b.actor_mut(i).set_position((9., 3.));
        step(&mut b, held);
        assert_eq!(b.actors()[i].blocker(), Some(0));
        b.actor_mut(i).set_position((9., 9.));
        b.release(i);
        step(&mut b, 2);
        assert_eq!(b.actors()[i].blocker(), None);
        b.actor_mut(i).set_position((9., 3.));
        step(&mut b, 60);
        // The passive trample comes on frames 74, 149, ...
        let hits = &b.content().get::<Hits>().unwrap().0;
        let stomps = hits.iter().filter(|h| h.1 == 0 && h.0 % 75 != 74);
        stomps.map(|h| h.0).collect::<Vec<_>>()
    };
    // Released once the stomp is over, but within its two-second cooldown.
    // Back in contact on frame 142, it is held at the operator's next search, on 144.
    assert_eq!(run(50), [124, 178]);
    // Released before the stomp's attack event: the new block starts it over.
    assert_eq!(run(10), [136]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn beast_interrupt_before_but_not_after_attack_event() {
    for (delay, stomps) in [(6, 0), (23, 1)] {
        let key = "enemy_2124_dyjsfg";
        let mut b = build(&field(key));
        b.actor_mut(0)
            .put(Buff::new("test:block", json!({"blockCnt":3})));
        step(&mut b, 90);
        let i = enemy_index(&b, key);
        b.actor_mut(i).set_position((9., 3.));
        step(&mut b, delay);
        assert!(b.status(0, i, Status::Stun, 2.));
        step(&mut b, 50 - delay);
        let hits = &b.content().get::<Hits>().unwrap().0;
        assert_eq!(
            hits.iter().filter(|h| h.1 == 0 && h.0 >= 90).count(),
            stomps,
            "{delay}: {hits:?}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn deer_lasso_stuns_and_strikes_at_release_then_ticks() {
    let mut b = build(&field(DEER));
    use simcore_engine::engine::Flag;
    step(&mut b, 1296);
    assert!(!b.actors()[0].flag(Flag::Stun));
    step(&mut b, 3);
    assert!(b.actors()[0].flag(Flag::Stun));
    step(&mut b, 32);
    let h = &b.content().get::<Hits>().unwrap().0;
    let ticks: Vec<_> = h.iter().filter(|t| t.0 >= 1267).map(|t| t.0).collect();
    // The attachment frame may also be the first buff update.
    assert!(matches!(ticks.as_slice(), [1298, 1326..=1327]), "{ticks:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_link_requires_continuous_exposure() {
    #[derive(Debug, Default)]
    struct Links(Vec<i32>);
    let run = |crossing: bool| {
        let mut spec = field("enemy_9017_achunt_2");
        // The springs stand before the hunter, as on its level.
        spec["spawns"][0]["time"] = json!(0.1);
        spec["routes"][0]["start"] = json!([3, 13]);
        let spring = "enemy_9018_actrpa";
        spec["routes"][0]["end"] = json!([3, 0]);
        spec["spawns"]
            .as_array_mut()
            .unwrap()
            .push(json!({"enemyKey":spring,"routeIndex":0,"time":0,"count":1}));
        if !crossing {
            spec["spawns"][1]["count"] = json!(2);
            spec["spawns"][1]["interval"] = json!(0);
            spec["routes"].as_array_mut().unwrap().push(
                json!({"motion":"WALK","start":[3,5],"end":[3,0],"steps":[{"t":"wait","s":999}]}),
            );
            spec["spawns"][1]["routeIndex"] = json!(1);
        }
        let mut b = build(&spec);
        b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
            if j == 0 && d.tags.contains(&"faithLink") {
                let f = (b.time() * 30.).round() as i32;
                b.content_mut().get_or_default::<Links>().0.push(f);
            }
        });
        if crossing {
            step(&mut b, 3);
            let j = enemy_index(&b, spring);
            for (x, y, n) in [(5., 5., 24), (5., 3., 10), (5., 5., 10), (5., 3., 61)] {
                b.actor_mut(j).set_position((x, y));
                step(&mut b, n);
            }
        } else {
            step(&mut b, 95);
            assert_eq!(
                b.actors()
                    .iter()
                    .filter(|a| a.is_alive() && a.key() == spring)
                    .count(),
                2
            );
        }
        b.content().get::<Links>().unwrap().0.clone()
    };
    assert_eq!(run(false), [34, 64, 94]);
    assert_eq!(run(true), [76, 106]);
}

fn flower_contact() -> (Battle, usize) {
    let key = "enemy_10003_trwlpl_2";
    let mut spec = field(key);
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_3_16_a");
    let mut b = build(&spec);
    step(&mut b, 1);
    let i = enemy_index(&b, key);
    b.actor_mut(i).set_position((9.5, 3.));
    step(&mut b, 10);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    assert!(b.actors()[0].is_alive());
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flower_bites_then_holds_the_card_until_digestion_ends() {
    let (mut b, i) = flower_contact();
    step(&mut b, 11);
    assert!(b.actors()[0].is_alive());
    step(&mut b, 7);
    assert!(!b.actors()[0].is_alive());
    assert_eq!(b.actors()[i].blocker(), None);
    assert!(b.actors()[0].redeployment_at().is_infinite());
    assert!(!b.status(0, i, Status::Stun, 1.));
    step(&mut b, 600);
    assert!(!b.actors()[0].is_alive());
    assert!(b.actors()[0].redeployment_at().is_infinite());
    step(&mut b, 25);
    let ready = b.actors()[0].redeployment_at();
    assert!(ready.is_finite() && ready > b.time(), "{ready}");
    assert!(b.status(0, i, Status::Stun, 1.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flower_defeat_releases_the_card_without_resetting_the_timer() {
    let (mut b, i) = flower_contact();
    step(&mut b, 80);
    assert!(!b.actors()[0].is_alive());
    assert!(b.actors()[0].redeployment_at().is_infinite());
    b.kill_wave_actor(i, None);
    assert!(b.actors()[0].redeployment_at() <= b.time());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flower_can_be_interrupted_before_the_bite() {
    let (mut b, i) = flower_contact();
    assert!(b.status(0, i, Status::Stun, 3.));
    step(&mut b, 50);
    assert!(b.actors()[0].is_alive());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flower_walks_into_range_and_releases_a_real_deployment() {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid":1,"kind":"chess","chessId":"chess_char_3_16_a","row":10,"col":5,"dir":"RIGHT","items":[]}]);
    spec["flags"] = json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0});
    spec["routes"] = json!([{"motion":"WALK","start":[10,8],"end":[10,0],"checkpoints":[]}]);
    let key = "enemy_10003_trwlpl_2";
    spec["spawns"] = json!([{"time":0,"enemyKey":key,"count":1,"routeIndex":0},{"time":60,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    b.actor_mut(0)
        .put(Buff::new("test:noAttack", json!({"atkMul":0})));
    step(&mut b, 1);
    let i = enemy_index(&b, key);
    let first = b.actors()[0].deployment();
    for f in 2..=500 {
        step(&mut b, 1);
        if !b.actors()[0].is_alive() {
            assert!(f > 60 && b.actors()[i].position().0 < 6.4);
            let pos = b.actors()[i].position();
            step(&mut b, 90);
            assert_eq!(b.actors()[i].position(), pos);
            assert!(!b.actors()[0].is_alive());
            b.kill_wave_actor(i, None);
            step(&mut b, 7);
            assert!(b.actors()[0].is_alive());
            assert_ne!(b.actors()[0].deployment(), first);
            return;
        }
    }
    panic!(
        "no bite at {:?}, blocker {:?}",
        b.actors()[i].position(),
        b.actors()[i].blocker()
    );
}

fn guard_and_blade(guard: &str, distance: f64) -> (Battle, usize) {
    let blade = "enemy_1175_dushdo_2";
    let mut spec = field(guard);
    spec["routes"][0]["end"] = json!([3, 0]);
    spec["spawns"]
        .as_array_mut()
        .unwrap()
        .push(json!({"enemyKey":blade,"routeIndex":0,"time":0,"count":1}));
    let mut b = build(&spec);
    step(&mut b, 3);
    let i = enemy_index(&b, blade);
    let (x, y) = b.actors()[enemy_index(&b, guard)].position();
    b.actor_mut(i).set_position((x, y - distance));
    step(&mut b, 45);
    assert!(b.actors()[i].is_alive());
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn holy_guard_field_has_no_target_free_filter() {
    for guard in ["enemy_1174_duholy", "enemy_1174_duholy_2"] {
        let (mut b, i) = guard_and_blade(guard, 0.8);
        let field = |b: &Battle| b.actors()[0].buffs().iter().any(|f| f.key == "ab:forceField");
        let at = b.actors()[i].position();
        b.reposition_enemy(i, (17., 3.));
        step(&mut b, 2);
        assert!(!field(&b));
        let mut buff = Buff::new("test:invincible", json!({}));
        buff.flags = json!({"invulnerable": true});
        b.actor_mut(0).put(buff);
        b.reposition_enemy(i, at);
        step(&mut b, 2);
        assert!(field(&b), "{guard}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn guard_and_blade_activate_at_the_same_distance() {
    // Each trigger circle has its enemy's rangeRadius 1.4, met by the other one's collider of 0.1.
    for guard in ["enemy_1174_duholy", "enemy_1174_duholy_2"] {
        for (distance, active) in [
            (0.8, true),
            (1.6, false),
            (1.25, true),
            (1.45, true),
            (1.55, false),
        ] {
            let (b, i) = guard_and_blade(guard, distance);
            let frames = (b.actors()[i].interval() * 30.).round() as i32;
            let field = b.actors()[0]
                .buffs()
                .iter()
                .any(|f| f.key == "ab:forceField");
            assert_eq!(
                (frames, field),
                (if active { 24 } else { 63 }, active),
                "{guard}, {distance} tiles"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blade_subtracts_time_before_interval_modifiers() {
    for (distance, base) in [(1.6, 2.1), (0.8, 0.8)] {
        let (mut b, i) = guard_and_blade("enemy_1174_duholy_2", distance);
        assert!((b.actors()[i].interval() - base).abs() < 1e-6);
        // Synthetic modifier isolates the order of the two attribute layers.
        b.actor_mut(i)
            .put(Buff::new("test:interval", json!({"batPct":0.25})));
        let interval = b.actors()[i].interval();
        assert!(
            (interval - base * 1.25).abs() < 1e-6,
            "{distance} tiles: {interval}s"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_plate_retreats_after_impact_for_both_damage_paths() {
        use simcore_model::combat::DamageType;
    let mut b = build(&field("enemy_9029_acfnc_2"));
    step(&mut b, 830);
    let j = enemy_index(&b, "enemy_9027_acfnca");
    let k = b
        .actors()
        .iter()
        .rposition(|a| a.key() == "enemy_9027_acfnca")
        .unwrap();
    let x = |b: &Battle, i: usize| b.actors()[i].position().0;
    assert_eq!((x(&b, j), x(&b, k)), (3., 17.));
    assert!(b.actors()[j].buffs().iter().any(|f| f.key == "reg:flyhold"));
    let damage = |n| crate::support::ordinary_damage(None, DamageType::True, n);
    assert_eq!(b.deal_skipped_damage(j, damage(500.)), 500.);
    step(&mut b, 4);
    assert!((x(&b, j) - 3.05).abs() < 1e-6, "skipped {}", x(&b, j));
    assert_eq!(x(&b, k), 17.);
    assert_eq!(b.deal_damage(k, damage(500.)), 500.);
    step(&mut b, 4);
    assert!((x(&b, k) - 16.95).abs() < 1e-6, "normal {}", x(&b, k));
    // The five-target limit ends the outward charge. The retreat continues.
    assert_eq!(b.deal_skipped_damage(j, damage(5000.)), 5000.);
    step(&mut b, 15);
    assert!((x(&b, j) - 3.30).abs() < 1e-6);
    step(&mut b, 16);
    assert!((x(&b, j) - 3.55).abs() < 1e-6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_plate_returns_on_normal_hits_and_breaks_both_at_the_hidden_mech() {
        use simcore_model::combat::DamageType;
    let mut b = build(&field("enemy_9029_acfnc_2"));
    step(&mut b, 830);
    let j = enemy_index(&b, "enemy_9027_acfnca");
    let hit = |n| crate::support::ordinary_damage(None, DamageType::True, n);
    assert_eq!(b.deal_damage(j, hit(250.)), 250.);
    step(&mut b, 3);
    assert!(
        (b.actors()[j].position().0 - 3.025).abs() < 1e-6,
        "normal {}",
        b.actors()[j].position().0
    );
    // The remainder of the first 250 is used for the next quotient.
    assert_eq!(b.deal_skipped_damage(j, hit(250.)), 250.);
    step(&mut b, 4);
    assert!((b.actors()[j].position().0 - 3.075).abs() < 1e-6);
    assert_eq!(b.deal_skipped_damage(j, hit(52000.)), 52000.);
    let count = |b: &Battle| {
        b.actors()
            .iter()
            .filter(|a| a.is_alive() && a.key() == "enemy_9027_acfnca")
            .count()
    };
    step(&mut b, 296);
    assert_eq!(count(&b), 2);
    step(&mut b, 12);
    assert_eq!(count(&b), 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_normal_mech_lacks_the_hidden_armor_kill_aura() {
    let mut b = build(&field("enemy_9029_acfnc"));
    step(&mut b, 2);
    b.set_match_pool_hp(400000.).unwrap();
    step(&mut b, 18 + 75);
    let j = enemy_index(&b, "enemy_9027_acfnca");
    b.reposition_enemy(j, (8.1, 4.));
    step(&mut b, 4);
    assert!(b.actors()[j].is_alive());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_quintus_waits_for_a_modifier_at_both_growth_thresholds() {
        use simcore_model::combat::DamageType;
    let key = "enemy_1521_dslily";
    let mut b = build(&field(key));
    b.actor_mut(0).set_no_attack(true);
    step(&mut b, 12);
    let i = enemy_index(&b, key);
    let base = b.actors()[i].attack();
    let check = |b: &Battle, factor: f64| {
        let atk = b.actors()[i].attack();
        assert!(
            (atk - base * factor).abs() < 1e-5,
            "attack {atk}, base {base}, expected x{factor}"
        );
    };
    let hit = |n| crate::support::ordinary_damage(None, DamageType::True, n);
    for (before, after) in [(1., 1.4), (1.4, 1.7)] {
        assert_eq!(b.deal_damage(i, hit(240000.)), 240000.);
        check(&b, before);
        assert_eq!(b.deal_skipped_damage(i, hit(100000.)), 100000.);
        step(&mut b, 30);
        check(&b, before);
        assert_eq!(b.deal_damage(i, hit(1.)), 1.);
        check(&b, after);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_quintus_keeps_countdown_and_strict_hp_threshold_separate() {
        use simcore_model::combat::DamageType;
    let key = "enemy_1521_dslily";
    let mut b = build(&field(key));
    b.actor_mut(0).set_no_attack(true);
    step(&mut b, 15);
    let i = enemy_index(&b, key);
    let base = b.actors()[i].attack();
    let hit = |n| crate::support::ordinary_damage(None, DamageType::True, n);
    // Exactly 33% of the 996000 pool. Only the countdown can grow him here.
    assert_eq!(b.deal_damage(i, hit(200000.)), 200000.);
    assert_eq!(b.deal_damage(i, hit(128680.)), 128680.);
    step(&mut b, 73 * 30);
    assert_eq!(b.actors()[i].attack(), base);
    step(&mut b, 2 * 30);
    assert!((b.actors()[i].attack() - base * 1.4).abs() < 1e-5);
    assert_eq!(b.deal_damage(i, hit(200000.)), 200000.);
    assert_eq!(b.deal_damage(i, hit(130000.)), 130000.);
    assert!((b.actors()[i].attack() - base * 1.7).abs() < 1e-5);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_wolf_cage_waits_for_a_modifier_on_the_wolf() {
        use simcore_model::combat::DamageType;
    let mut spec = field("enemy_1535_wlfmster");
    spec["players"][0]["units"].as_array_mut().unwrap().push(json!(
        {"uid":2,"kind":"chess","chessId":"chess_char_1_03_a","row":3,"col":7,"dir":"RIGHT","items":[]}
    ));
    let mut b = build(&spec);
    b.actor_mut(0).set_no_attack(true);
    b.actor_mut(1).set_no_attack(true);
    let caged = |b: &Battle| {
        b.actors()[..2]
            .iter()
            .all(|a| a.buffs().iter().any(|f| f.key == "ab:fearCage"))
    };
    for _ in 0..2100 {
        step(&mut b, 1);
        if caged(&b) {
            break;
        }
    }
    assert!(caged(&b), "expected FearCage");
    let i = enemy_index(&b, "enemy_1535_wlfmster");
    let hit = |n| crate::support::ordinary_damage(None, DamageType::True, n);
    assert_eq!(b.deal_damage(i, hit(150000.)), 150000.);
    step(&mut b, 6);
    assert!(caged(&b));
    assert_eq!(b.deal_skipped_damage(i, hit(60000.)), 60000.);
    step(&mut b, 20);
    assert!(caged(&b), "skipped damage released the cage");
    b.deal_damage(0, hit(1.));
    assert!(caged(&b));
    assert_eq!(b.deal_damage(i, hit(1.)), 1.);
    for ally in &b.actors()[..2] {
        assert!(
            !ally.buffs().iter().any(|f| f.key == "ab:fearCage"),
            "ordinary damage should release both immediately"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skip_event_wolf_records_hp_at_cast_and_checks_non_damage_modifiers() {
        use simcore_model::combat::DamageType;
    let key = "enemy_1535_wlfmster";
    let mut b = build(&field(key));
    b.actor_mut(0).set_no_attack(true);
    step(&mut b, 12);
    let i = enemy_index(&b, key);
    let hit = |n| crate::support::ordinary_damage(None, DamageType::True, n);
    assert_eq!(b.deal_damage(i, hit(99600.)), 99600.);
    let caged = |b: &Battle| b.actors()[0].buffs().iter().any(|f| f.key == "ab:fearCage");
    for _ in 0..2100 {
        step(&mut b, 1);
        if caged(&b) {
            break;
        }
    }
    assert!(caged(&b));
    // Cast at 90%. Exactly 70% does not release: the HP ratio must fall below it.
    assert_eq!(b.deal_damage(i, hit(199200.)), 199200.);
    step(&mut b, 6);
    assert!(caged(&b));
    assert_eq!(b.deal_skipped_damage(i, hit(1000.)), 1000.);
    assert!(caged(&b));
    let mut element = crate::support::ordinary_damage(Some(0), DamageType::Element, 10.);
    element.element = Some("neural");
    b.deal_damage(i, element);
    assert!(b.actors()[i].element_gauge("neural") > 0.);
    assert!(!caged(&b));
}

fn aura_pair_field(key: &str, target: &str) -> (Battle, Vec<usize>, usize) {
    let mut spec = field(target);
    spec["routes"][0]["end"] = json!([3, 0]);
    spec["spawns"]
        .as_array_mut()
        .unwrap()
        .push(json!({"enemyKey":key,"routeIndex":0,"time":0,"count":2,"interval":0}));
    let mut b = build(&spec);
    step(&mut b, 4);
    let j = enemy_index(&b, target);
    let sources: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| (i != j && a.key() == key).then_some(i))
        .collect();
    assert_eq!(sources.len(), 2);
    let j = if key == "enemy_1042_frostd" { 0 } else { j };
    b.actor_mut(j).set_position((9., 3.));
    for &i in &sources {
        b.reposition_enemy(i, (3., 3.));
    }
    step(&mut b, 38);
    (b, sources, j)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_auras_apply_on_entry_and_drop_on_exit_or_source_death() {
    for (key, buff) in [
        ("enemy_1042_frostd", "ab:frost"),
        ("enemy_1017_defdrn", "ab:defdrn"),
        ("enemy_1355_mrfly", "ab:mrfly"),
        ("enemy_1355_mrfly_2", "ab:mrfly"),
        ("enemy_10229_agactr_2", "ab:agactr"),
        ("enemy_10196_ubba", "reg:ubba"),
        ("enemy_1169_duphlx", "ab:phalanx"),
        ("enemy_1169_duphlx_2", "ab:phalanx"),
    ] {
        let target = if buff == "ab:phalanx" {
            key
        } else {
            "enemy_1007_slime"
        };
        let (mut b, s, j) = aura_pair_field(key, target);
        let active = |b: &Battle| {
            b.actors()[j]
                .buffs()
                .iter()
                .any(|f| f.key.starts_with(buff))
        };
        assert!(!active(&b), "{key} outside");
        b.reposition_enemy(s[0], (9.5, 3.));
        step(&mut b, 1);
        assert!(active(&b), "{key} entered");
        b.reposition_enemy(s[0], (3., 3.));
        step(&mut b, 1);
        assert!(!active(&b), "{key} left");
        b.reposition_enemy(s[0], (9.5, 3.));
        step(&mut b, 1);
        assert!(active(&b), "{key} returned");
        b.kill_wave_actor(s[0], None);
        assert!(!active(&b), "{key} died");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_chef_stands_in_its_own_aura_and_a_drone_does_not() {
    for (key, buff, own) in [("enemy_10229_agactr_2", "ab:agactr", true), ("enemy_1017_defdrn", "ab:defdrn", false)] {
        let mut b = build(&field(key));
        step(&mut b, 10);
        let chef = &b.actors()[enemy_index(&b, key)];
        assert_eq!(chef.buffs().iter().any(|f| f.key.starts_with(buff)), own, "{key}");
        if own {
            // Resistance 20 + 25; its interval of 4 s at 150 attack speed.
            assert_eq!(chef.defenses().1, 45.);
            assert!((chef.interval() - 4. / 1.5).abs() < 1e-6, "{}", chef.interval());
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_horn_picks_its_second_target_around_itself() {
    for key in ["enemy_1373_ltnhor", "enemy_1373_ltnhor_2"] {
        for (col, struck) in [(10, true), (7, false)] {
            let mut spec = field(key);
            spec["spawns"][0].as_object_mut().unwrap().remove("tag");
            spec["routes"][0]["start"] = json!([3, 9]);
            spec["routes"][0]["end"] = json!([3, 15]);
            // The horn stands at 9: with the blocker at 8, a unit at 7 is a tile from the blocker and two from the horn.
            spec["players"][0]["units"][0]["col"] = json!(8);
            let mut other = spec["players"][0]["units"][0].clone();
            other["uid"] = json!(2);
            other["col"] = json!(col);
            spec["players"][0]["units"].as_array_mut().unwrap().push(other);
            let mut b = build(&spec);
            step(&mut b, 1);
            let i = enemy_index(&b, key);
            let mut hold = Buff::new("test:hold", Value::Null);
            hold.persist = true;
            hold.flags = json!({"noMove":true});
            b.actor_mut(i).put(hold);
            step(&mut b, 400);
            let all = &b.content().get::<Hits>().unwrap().0;
            let frames = |j: usize| all.iter().filter(|h| h.1 == j).map(|h| h.0).collect::<Vec<_>>();
            let (first, second) = (frames(0), frames(1));
            assert!(first.len() + second.len() >= 3, "{key} {first:?} {second:?}");
            let doubled = first.iter().any(|f| second.iter().any(|g| (f - g).abs() <= 3));
            assert_eq!(doubled, struck, "{key} {col} {first:?} {second:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_aura_death_removes_only_that_sources_grant() {
    for (key, per, stacked) in [
        ("enemy_1017_defdrn", 300., false),
        ("enemy_1169_duphlx", 200., true),
    ] {
        let (mut b, s, j) = aura_pair_field(key, if stacked { key } else { "enemy_1007_slime" });
        let base = b.actors()[j].defense();
        for &i in &s {
            b.reposition_enemy(i, (9.5, 3.));
        }
        step(&mut b, 18);
        assert_eq!(
            b.actors()[j].defense(),
            base + if stacked { 2. * per } else { per }
        );
        b.kill_wave_actor(s[0], None);
        assert_eq!(b.actors()[j].defense(), base + per);
        b.kill_wave_actor(s[1], None);
        assert_eq!(b.actors()[j].defense(), base);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn operator_second_cold_freezes_for_its_own_duration_and_clears_cold() {
    let mut spec = field("enemy_1007_slime");
    spec["routes"][0]["end"] = json!([3, 0]);
    for key in ["enemy_1067_snslime_2", "enemy_1191_krgrg"] {
        spec["spawns"]
            .as_array_mut()
            .unwrap()
            .push(json!({"enemyKey":key,"routeIndex":0,"time":0,"count":1}));
    }
    let mut b = build(&spec);
    step(&mut b, 5);
    let long = enemy_index(&b, "enemy_1067_snslime_2");
    let short = enemy_index(&b, "enemy_1191_krgrg");
    let source = enemy_index(&b, "enemy_1007_slime");
    let left = |b: &Battle, k: &str| {
        b.actors()[0]
            .buffs()
            .iter()
            .find(|f| f.key == k)
            .map_or(0., |f| f.left)
    };
    assert!(b.actors()[long].is_alive());
    b.reposition_enemy(long, (9.5, 3.));
    b.kill_wave_actor(long, None);
    step(&mut b, 32);
    assert!(left(&b, "cold") > 9. && left(&b, "freeze") == 0.);
    assert!(b.actors()[short].is_alive());
    b.reposition_enemy(short, (9.5, 3.));
    b.kill_wave_actor(short, None);
    step(&mut b, 38);
    let frozen = left(&b, "freeze");
    assert!(
        (4.8..=5.).contains(&frozen),
        "freeze {frozen}, cold {}",
        left(&b, "cold")
    );
    assert_eq!(left(&b, "cold"), 0.);
    step(&mut b, 152);
    assert_eq!(left(&b, "freeze"), 0.);
    assert!(b.status(source, 0, Status::Cold, 5.));
    assert!(left(&b, "cold") > 0. && left(&b, "freeze") == 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cold_on_a_frozen_operator_extends_freeze_without_cold() {
    let mut b = build(&field("enemy_1007_slime"));
    step(&mut b, 4);
    let i = enemy_index(&b, "enemy_1007_slime");
    for span in [2., 5., 10.] {
        assert!(b.status(i, 0, Status::Cold, span));
    }
    let ally = &b.actors()[0];
    assert!(!ally.buffs().iter().any(|f| f.key == "cold"));
    assert!(
        ally.buffs()
            .iter()
            .any(|f| f.key == "freeze" && f.left == 10.)
    );
    // An enemy under two colds is frozen for the longer one.
    assert!(b.status(0, i, Status::Cold, 10.));
    assert!(b.status(0, i, Status::Cold, 5.));
    assert!(
        b.actors()[i]
            .buffs()
            .iter()
            .any(|f| f.key == "freeze" && f.left == 10.)
    );
}

fn rockfall_field(interval: f64) -> (Battle, usize) {
    let key = "enemy_1521_dslily";
    let mut b = build(&field(key));
    b.actor_mut(0).set_no_attack(true);
    step(&mut b, 1120); // Rockfall ready at 37 s, Tidewater not until 45 s.
    let i = enemy_index(&b, key);
    b.actor_mut(i).replace_base_attack_interval(interval);
    b.actor_mut(i).set_attack_timing(0., None);
    b.content_mut().get_or_default::<Hits>().0.clear();
    step(&mut b, 1);
    assert!(b.actors()[i].attack_cooldown() > 0.);
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_rockfall_lands_one_second_after_skill_01_attack_event() {
    for (interval, expected) in [(3.5, 58), (1.5, 44)] {
        let (mut b, _) = rockfall_field(interval);
        // Stop before the next basic attack and its elemental damage.
        step(&mut b, expected as usize + 3);
        let h = &b.content().get::<Hits>().unwrap().0;
        let frames: Vec<_> = h
            .iter()
            .filter(|(_, j, attack)| *j == 0 && !attack)
            .map(|(f, _, _)| f - 1120)
            .collect();
        assert!(
            frames.len() == 1 && (frames[0] - expected).abs() <= 1,
            "{interval}s: {h:?}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_rockfall_cancels_only_before_its_attack_event() {
    for (delay, expected) in [(12, 0), (35, 1)] {
        let (mut b, i) = rockfall_field(3.5);
        step(&mut b, delay);
        // Isolate the attack-state boundary; the real boss is stun immune.
        let mut stop = Buff::new("test:interrupt", Value::Null);
        stop.flags = json!({"stun":true});
        stop.left = 0.2;
        b.actor_mut(i).put(stop);
        step(&mut b, 64 - delay);
        let hits = &b.content().get::<Hits>().unwrap().0;
        assert_eq!(
            hits.iter().filter(|(_, j, atk)| *j == 0 && !atk).count(),
            expected,
            "{delay}: {hits:?}"
        );
    }
}

fn duskls_hit(b: &mut Battle, i: usize) {
        use simcore_model::combat::DamageType;
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1e7);
    hit.ignore_select = true;
    b.deal_damage(i, hit);
}

fn duskls_field(key: &str) -> (Battle, usize, f64) {
    let mut spec = field("enemy_1007_slime");
    spec["routes"][0]["end"] = json!([3, 0]);
    spec["spawns"]
        .as_array_mut()
        .unwrap()
        .push(json!({"enemyKey":key,"routeIndex":0,"time":0,"count":1}));
    let mut b = build(&spec);
    b.actor_mut(0).set_no_attack(true);
    step(&mut b, 10);
    let i = enemy_index(&b, key);
    let hp = b.actors()[i].max_hp();
    duskls_hit(&mut b, i);
    (b, i, hp)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn duskls_ember_returns_through_a_protected_rebirth() {
    use simcore_engine::engine::Flag;
    for key in ["enemy_1288_duskls", "enemy_1288_duskls_2"] {
        let (mut b, i, hp) = duskls_field(key);
        step(&mut b, 15);
        assert!(b.actors()[i].flag(Flag::Invulnerable), "{key}");
        step(&mut b, 305);
        assert!(!b.actors()[i].flag(Flag::Invulnerable), "{key}");
        assert_eq!(b.actors()[i].hp(), 5., "{key}");
        step(&mut b, 25);
        let a = &b.actors()[i];
        assert_eq!(a.max_hp(), hp, "{key}");
        assert!(
            a.flag(Flag::Invulnerable) && a.flag(Flag::Unblockable) && a.flag(Flag::NoMove),
            "{key} should still be reviving"
        );
        duskls_hit(&mut b, i);
        step(&mut b, 20);
        let a = &b.actors()[i];
        assert!(
            a.is_alive() && !a.flag(Flag::Invulnerable) && !a.flag(Flag::NoMove),
            "{key}"
        );
        assert_eq!(a.hp(), hp, "{key}");
        duskls_hit(&mut b, i);
        assert!(
            b.actors()[i].flag(Flag::Invulnerable),
            "{key} can enter ember again"
        );
    }
}

// Its blocker lets go as it falls, before the ember is invisible: nobody can pick it out from the moment the rebirth is
// over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn duskls_ember_of_a_blocked_enemy_is_unseen_at_once() {
    let (mut b, i, _) = duskls_field("enemy_1288_duskls");
    // Back on its feet, held by the operator, and down again.
    step(&mut b, 370);
    let (x, y) = b.actors()[0].position();
    b.actor_mut(i).set_position((x + 0.4, y));
    step(&mut b, 5);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    duskls_hit(&mut b, i);
    b.kill_wave_actor(0, None);
    step(&mut b, 32);
    assert!(b.actors()[i].is_alive() && b.actors()[i].stealthed());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn duskls_destroyed_ember_cannot_return() {
    let (mut b, i, _) = duskls_field("enemy_1288_duskls");
    step(&mut b, 60);
    for _ in 0..4 {
        duskls_hit(&mut b, i);
    }
    assert_eq!(b.actors()[i].hp(), 1.);
    duskls_hit(&mut b, i);
    assert!(!b.actors()[i].is_alive());
    step(&mut b, 305);
    assert!(!b.actors()[i].is_alive());
}

// The leader starts at (8, 3) and its mark stands at (6, 3), with a pit between them: the charge walks round it at the
// mode's speed and ends within 0.4 of the mark's tile, all in a few seconds.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_charges_round_a_pit_to_its_mark() {
    for seed in 1..9 {
        let mut spec = field("enemy_9017_achunt");
        spec["seed"] = json!(seed);
        spec["stageId"] = json!("act3autochess_m10");
        spec["players"][0]["units"][0]["col"] = json!(6);
        for end in ["start", "end"] {
            spec["routes"][0][end] = json!([3, 8]);
        }
        let mut b = build(&spec);
        assert!(!b.ground_at(7., 3.) && b.ground_at(8., 3.) && b.ground_at(6., 3.));
        step(&mut b, 1);
        let boss = enemy_index(&b, "enemy_9017_achunt");
        let charging = |b: &Battle| b.actors()[boss].buffs().iter().any(|v| v.key == "boss:charge");
        while !charging(&b) {
            step(&mut b, 1);
        }
        // At its first attack turn from 10 s on.
        assert!((10. ..14.).contains(&b.time()), "{}", b.time());
        let started = b.time();
        while charging(&b) {
            step(&mut b, 1);
            let (x, y) = b.actors()[boss].position();
            assert!(b.ground_at(x, y), "{seed} {x} {y}");
        }
        let (x, y) = b.actors()[boss].position();
        assert!((x - 6.).hypot(y - 3.) <= 0.4 + 0.05, "{seed} {x} {y}");
        assert!((2. ..5.).contains(&(b.time() - started)), "{seed} {}", b.time() - started);
    }
}

// The chalice does not share an execution, such as that of 逻各斯's first skill.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_chalice_takes_no_share_of_an_execution() {
    let mut spec = crate::damage_field::field(&["4_02"]);
    let mut chalice = spec["spawns"][0].clone();
    chalice["enemyKey"] = json!("enemy_1430_lrrook");
    spec["spawns"].as_array_mut().unwrap().push(chalice);
    let (mut b, _) = crate::damage_field::start(&spec);
    let find = |b: &Battle, key: &str| b.actors().iter().position(|a| a.key() == key).unwrap();
    let (slime, chalice) = (find(&b, "enemy_1007_slime"), find(&b, "enemy_1430_lrrook"));
    let mut lost = |tags: Vec<&'static str>| {
        let before = [slime, chalice].map(|i| b.actors()[i].hp());
        let mut hit = crate::support::sourceless_damage(DamageType::True, 1000., Some(0), Some(0));
        hit.tags = tags;
        b.deal_damage(slime, hit);
        [before[0] - b.actors()[slime].hp(), before[1] - b.actors()[chalice].hp()]
    };
    let shared = lost(vec!["skill"]);
    assert!(shared[0] < 1000. && shared[1] > 0., "{shared:?}");
    assert_eq!(lost(vec!["skill", "execute"]), [1000., 0.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn guard_system_on_high_ground_draws_enemies_beside_the_carrier() {
    use crate::equipment_field::{enemy, setup, start};
    use simcore_engine::engine::SkillActivation;

    let probe = start(&setup("chess_char_1_07_b", &[]));
    let grid = probe.battlefield();
    let beside = |(r, c): (i32, i32)| [(r + 1, c), (r, c - 1), (r, c + 1), (r - 1, c)];
    let (post, foot) = (9..=12)
        .flat_map(|r| (1..10).map(move |c| (r, c)))
        .filter(|&p| grid.can_stand_ranged(p) && !grid.passable(p))
        .find_map(|p| beside(p).into_iter().find(|&q| grid.passable(q) && !grid.is_goal(q)).map(|q| (p, q)))
        .unwrap();
    let mut spec = setup("chess_char_1_07_b", &["chess_item_6_06_e_a"]);
    let unit = &mut spec["players"][0]["units"][0];
    unit["row"] = json!(post.0);
    unit["col"] = json!(post.1);
    unit["skillIndex"] = json!(1);
    spec["routes"][0]["start"] = json!([foot.0, foot.1]);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["moveSpeed"] = json!(1.);
    let mut b = start(&spec);
    let i = enemy(&b);
    b.actor_mut(i).set_position((f64::from(foot.1) + 0.3, f64::from(foot.0)));
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..60 {
        step(&mut b, 1);
        if attracted(&b, i) {
            break;
        }
    }
    assert!(attracted(&b, i));
    step(&mut b, 45);
    assert!(attracted(&b, i));
    assert_eq!(b.actors()[i].position(), (f64::from(foot.1), f64::from(foot.0)));
}

// The lasso's catch is itself a hit of atk_scale 0.2, with the stun and before the first tick a second later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_deer_lasso_strikes_as_it_catches() {
    let mut b = build(&field(DEER));
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        if j == 0 && !d.is_attack() && d.kind == DamageType::Arts {
            let at = (b.time() * 30.).round() as i32;
            b.content_mut().get_or_default::<LassoHits>().0.push((at, d.amount));
        }
    });
    let caught = |b: &Battle| b.actors()[0].buffs().iter().any(|v| v.key == "boss:surge");
    while !caught(&b) {
        assert!(b.time() < 60.);
        step(&mut b, 1);
    }
    let hits = &b.content().get::<LassoHits>().expect("no hit").0;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits.iter().all(|h| (h.1 - 160.).abs() < 1e-6), "{hits:?}");
}

#[derive(Debug, Default)]
struct LassoHits(Vec<(i32, f64)>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_deer_sweep_strikes_one_operator_on_a_tile() {
    let mut spec = field(DEER);
    let mut other = spec["players"][0]["units"][0].clone();
    other["uid"] = json!(2);
    other["row"] = json!(2);
    spec["players"][0]["units"].as_array_mut().unwrap().push(other);
    let mut b = build(&spec);
    step(&mut b, 5);
    let at = b.actors()[0].position();
    b.actor_mut(1).set_position(at);
    step(&mut b, 55);
    assert_eq!(b.content().get::<Hits>().unwrap().0.iter().filter(|h| h.2).count(), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_chalice_off_the_map_takes_no_share() {
    let mut spec = crate::damage_field::field(&["4_02"]);
    let mut chalice = spec["spawns"][0].clone();
    chalice["enemyKey"] = json!("enemy_1430_lrrook");
    let mut route = spec["routes"][chalice["routeIndex"].as_u64().unwrap() as usize].clone();
    route["steps"] = json!([{"t":"DISAPPEAR"},{"t":"wait","s":999}]);
    chalice["routeIndex"] = json!(spec["routes"].as_array().unwrap().len());
    spec["routes"].as_array_mut().unwrap().push(route);
    spec["spawns"].as_array_mut().unwrap().push(chalice);
    let (mut b, _) = crate::damage_field::start(&spec);
    let find = |b: &Battle, key: &str| b.actors().iter().position(|a| a.key() == key).unwrap();
    let (slime, chalice) = (find(&b, "enemy_1007_slime"), find(&b, "enemy_1430_lrrook"));
    let from = b.actors()[chalice].position();
    b.actor_mut(slime).set_position(from);
    assert!(b.actors()[chalice].is_hidden());
    let before = [slime, chalice].map(|i| b.actors()[i].hp());
    b.deal_damage(slime, crate::support::sourceless_damage(DamageType::True, 1000., Some(0), Some(0)));
    assert_eq!([slime, chalice].map(|i| b.actors()[i].hp()), [before[0] - 1000., before[1]]);
}

/// The hidden gun at (3, 10) from the start, a spring at (3, 5) from `spring` on, and an operator between them at (3, 8).
fn gun_and_spring(spring: f64) -> Battle {
    let mut spec = field("enemy_9017_achunt_2");
    spec["spawns"].as_array_mut().unwrap().push(json!({"enemyKey":"enemy_9018_actrpa","routeIndex":1,"time":spring,"count":1}));
    spec["routes"].as_array_mut().unwrap().push(
        json!({"motion":"WALK","start":[3,5],"end":[3,0],"steps":[{"t":"wait","s":999}]}),
    );
    build(&spec)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gun_rays_wait_for_a_spring_and_its_next_attack() {
    let mut b = gun_and_spring(4.);
    b.hooks_mut().on_damage_taken.on(0, false, |b, _, d, _| {
        if d.tags.contains(&"faithLink") {
            let t = (b.time() * 1000.).round() as i32;
            b.content_mut().get_or_default::<Times>().0.push(t);
        }
    });
    step(&mut b, 120);
    assert!(b.content().get::<Times>().is_none());
    step(&mut b, 180);
    assert!(b.content().get::<Times>().is_some_and(|t| t.0.len() >= 3));
}
