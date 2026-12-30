use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};

const S1: &str = "skchr_angel_1";
const S2: &str = "skchr_angel_2";
const S3: &str = "skchr_angel_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const BLESS_ALLY: &str = "talent:angel_bless_ally";
const GROUND: &str = "trait:angel_ground";

#[derive(Clone, Copy, Debug)]
struct Angel {
    atk: f64,
    hp: f64,
    penetration: f64,
    penetration_duration: f64,
    penetration_limit: usize,
    ground_aspd: f64,
    ground_count: usize,
    blessing_count: usize,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let (scale, hits) = if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        ("atk_scale", "times")
    } else {
        if skill.id == S3 {
            push_mod(&mut skill.mods, "batFlat", 2. * n(bb, "base_attack_time", 0.));
        }
        ("attack@atk_scale", "attack@times")
    };
    skill.attack.enabled = true;
    skill.attack.attack_scale = Some(n(bb, scale, 1.));
    skill.attack.hits = Some(n(bb, hits, 1.).max(1.).floor() as usize);

    let talents = &d["namedTalents"];
    let trait_bb = &d["traitBb"];
    let cfg = Angel {
        atk: n(&talents[1]["bb"], "atk", 0.),
        hp: n(&talents[1]["bb"], "max_hp", 0.),
        penetration: n(&talents[0]["bb"], "def_penetrate_fixed", 0.),
        penetration_duration: n(&talents[0]["bb"], "duration", 0.),
        penetration_limit: n(&talents[0]["bb"], "max_stack_cnt", 0.) as usize,
        ground_aspd: n(trait_bb, "attack_speed", 0.),
        // How many other allies are blessed; she is not counted.
        blessing_count: if unit.tier == 6 && d["loadout"]["moduleId"] == "uniequip_002_angel" {
            2
        } else {
            1
        },
        ground_count: n(trait_bb, "cnt", 1.).max(1.).floor() as usize,
    };
    unit.talents.push(Talent::Permanent {
        key: "talent:angel_mag".into(),
        mods: vec![("aspd".into(), n(&talents[0]["bb"], "attack_speed", 0.))],
    });
    unit.talents.push(Talent::Permanent {
        key: "talent:angel_bless".into(),
        mods: vec![("atkPct".into(), cfg.atk), ("hpPct".into(), cfg.hp)],
    });
    unit.install_owned_hooks = Some(install_angel);
    unit.kit_config = Some(std::sync::Arc::new(cfg));
    Ok(())
}

#[derive(Debug, Default)]
struct Blessings {
    given: usize,
    collecting: bool,
}

fn bless_ally(b: &mut Battle, i: usize, cfg: Angel) {
    if !b.actors()[i].alive {
        return;
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Blessings>();
    state.collecting = false;
    let left = cfg.blessing_count.saturating_sub(state.given);
    if left == 0 {
        return;
    }
    let mut candidates: Vec<_> = (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            j != i
                && a.is_operator()
                && a.alive
        })
        .collect();
    for _ in 0..left.min(candidates.len()) {
        let j = candidates.swap_remove((b.rng_draw() * candidates.len() as f64) as usize);
        let mut buff = Buff::new(BLESS_ALLY, json!({"atkPct": cfg.atk, "hpPct": cfg.hp}));
        buff.source = Some(i);
        buff.independent_limit = Some(usize::MAX);
        b.actor_mut(j).put(buff);
        b.actor_mut(i).content_mut().get_or_default::<Blessings>().given += 1;
    }
}

const GROUND_RANGE: &[[i32; 2]] = &[
    [1, 0], [1, 1], [1, 2], [1, 3], [0, 0], [0, 1], [0, 2], [0, 3], [-1, 0], [-1, 1], [-1, 2], [-1, 3],
];

fn install_angel(b: &mut Battle, owner: usize) {
    b.hooks_mut().on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            for a in b.actors_mut() {
                if let Some(f) = a.buffs().iter().find(|f| f.key == BLESS_ALLY && f.source == Some(i)) {
                    a.remove_by_seq(f.seq);
                }
            }
        }
    });
    b.hooks_mut()
        .on_deploy
        .on_owned(owner, 0, false, |b, i, _| {
            let owner = b.hook_owner().unwrap();
            let cfg = *b.actors()[owner].unit_config::<Angel>().unwrap();
            if owner == i {
                b.actor_mut(i).content_mut().insert(Blessings { given: 0, collecting: true });
                let seq = b.actors()[i].deployment();
                b.after_effect(0., false, move |b| {
                    if b.actors()[i].deployment() == seq {
                        bless_ally(b, i, cfg);
                    }
                });
            } else if b.actors()[i].is_operator()
                && b.actors()[owner].content().get::<Blessings>()
                    .is_some_and(|s| !s.collecting && s.given < cfg.blessing_count)
            {
                bless_ally(b, owner, cfg);
            }
        });
    let cfg = *b.actors()[owner].unit_config::<Angel>().unwrap();
    if cfg.penetration_limit > 0 {
        // Triggers on damage after mitigation. A new layer helps the next
        // bullet, even against a different enemy in the same volley.
        b.hooks_mut().on_damage_output.from_unit(owner, 0, false, |b, i, _, _, _| {
            let a = &b.actors()[i];
            let cfg = a.unit_config::<Angel>().unwrap();
            let key = "angel:penetration";
            let stacks = a.buffs().iter().find(|f| f.key == key).map_or(0, |f| f.stacks);
            let mut buff = Buff::new(key, json!({"defIgnoreFlat": cfg.penetration}));
            buff.left = cfg.penetration_duration;
            buff.stacks = (stacks + 1).min(cfg.penetration_limit);
            b.actor_mut(i).put(buff);
        });
    }
    install_ground_aspd(b, owner, GROUND, Some(GROUND_RANGE), cfg.ground_count, cfg.ground_aspd);
}
