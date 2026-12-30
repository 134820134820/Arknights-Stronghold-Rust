// Misery with S3, as a 补位 stand-in.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Pull};

pub(super) const SKILLS: &[&str] = &["skchr_acspec_3"];

const AROUND4: &[[i32; 2]] = &[[0, 0], [-1, 0], [0, 1], [1, 0], [0, -1]];
const RING_X4: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
const PULL_TAG: &str = "acspec:pull";

#[derive(Debug)]
struct Misery {
    range: Vec<[i32; 2]>,
    damage: f64,
    force: f64,
    sluggish: f64,
    lone_enemy_atk: f64,
    enemy_count: usize,
    module_atk: f64,
}

#[derive(Debug, Default)]
struct LandedPulls(Vec<usize>);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talents = &d["namedTalents"];
    let t0 = &talents[0]["bb"];
    let t1 = &talents[1]["bb"];
    s.kind = SkillKind::Passive;
    u.profile.two_hit_chance = n(t0, "attack@prob", 0.);
    let talent_atk = n(t0, "atk", 0.);
    if talent_atk != 0. {
        u.talents.push(Talent::Permanent {
            key: "acspec:t1".into(),
            mods: vec![("atkPct".into(), talent_atk)],
        });
    }
    u.install_owned_hooks = Some(install_misery);
    u.kit_config = Some(std::sync::Arc::new(Misery {
        range: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| RING_X4.to_vec()),
        damage: n(bb, "atk_scale", 0.),
        force: n(bb, "force", 0.),
        sluggish: n(bb, "sluggish", 2.5),
        lone_enemy_atk: n(t1, "atk", 0.),
        enemy_count: n(t1, "cnt", 1.).floor().max(1.) as usize,
        module_atk: n(&d["traitBb"], "atk", 0.),
    }));
    Ok(())
}

fn enemies_around4(b: &Battle, i: usize) -> usize {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(j, a)| a.is_enemy() && a.alive && !a.hidden && b.inside_range(i, *j, AROUND4))
        .count()
}

fn refresh(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Misery>().filter(|_| a.alive && !a.hidden) else {
        return;
    };
    let (r, col) = a.tile();
    // Allied summons that occupy a tile also break the solo bonus.
    let lonely = c.module_atk > 0.
        && !b.actors().iter().any(|ally| {
            let (y, x) = ally.rest_tile();
            ally.alive
                && ally.is_operator()
                && (r - y).abs() + (col - x).abs() == 1
        });
    let want = [
        (
            "acspec:t2",
            enemies_around4(b, i) == c.enemy_count,
            c.lone_enemy_atk,
        ),
        ("acspec:module", lonely, c.module_atk),
    ];
    let a = b.actor_mut(i);
    for (key, on, atk) in want {
        let present = a.buffs().iter().any(|v| v.key == key);
        if on && !present {
            a.put(Buff::new(key, json!({"atkPct": atk})));
        } else if !on && present {
            a.remove(key);
        }
    }
}

fn space_burst(b: &mut Battle, i: usize) {
    let Some(c) = b.actors()[i].unit_config::<Misery>() else {
        return;
    };
    let around = b.grid_targets_unsorted(i, &c.range, true);
    let (damage, force, sluggish) = (c.damage, c.force, c.sluggish);
    for &j in &around {
        let mut hit = space_hit(i, b.actors()[i].s.atk * damage);
        hit.is_skill = true;
        hit.tags = vec!["skill", "acspec:burst"];
        b.deal_damage(j, hit);
    }
    let pull_hook = b
        .hooks_mut()
        .on_damage_taken
        .from_unit(i, 1000, false, |b, owner, j, hit, _| {
            if hit.tags.contains(&PULL_TAG) {
                b.actor_mut(owner)
                    .content_mut()
                    .get_or_default::<LandedPulls>()
                    .0
                    .push(j);
            }
        });
    for j in around {
        if b.actors()[j].alive && b.actors()[j].blocker.is_none() {
            let mut hit = space_hit(i, 0.);
            hit.is_skill = true;
            hit.tags = vec!["skill", PULL_TAG];
            b.deal_damage(j, hit);
        }
    }
    pull_hook.remove();
    let pulls = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<LandedPulls>()
        .map(|landed| std::mem::take(&mut landed.0))
        .unwrap_or_default();
    for j in pulls {
        if b.actors()[j].alive {
            let front = b.front(i);
            b.pull_enemy(i, j, Pull::draw(force, front, 0.5));
            if b.actors()[j].alive {
                b.status(i, j, Status::Sluggish, sluggish);
            }
        }
    }
}

fn install_misery(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    h.on_tick
        .watch(unit, Watch::ANYONE, |b, _| refresh(b, b.hook_owner().unwrap()));
    h.on_battle_start
        .on_owned(unit, 0, false, |b| refresh(b, b.hook_owner().unwrap()));
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            refresh(b, i);
        }
    });
    h.on_deploy.on_owned(unit, -10, false, |b, i, _| {
        let a = &b.actors()[i];
        if b.hook_owner() == Some(i) && a.alive && !a.is_move_deployment() {
            space_burst(b, i);
        }
    });
}

fn space_hit(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Phys,
        amount,
        DamagePath::Melee,
        AttackType::Normal,
    )
}

#[test]
fn space_hit_classification() {
    let hit = space_hit(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Phys, DamagePath::Melee, AttackType::Normal),
    );
}
