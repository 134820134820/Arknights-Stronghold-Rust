use super::*;
use simcore_engine::engine::{Battle, SpGainOptions, SpSource};

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_bpipe_2", "skchr_bpipe_3"];

#[derive(Clone, Copy, Debug)]
struct Bagpipe {
    chance: f64,
    talent_scale: f64,
    low_hp: f64,
    low_hp_scale: f64,
    landed_sp: f64,
}

const EXTRA: &str = "bpipe:extra";
const VANGUARD_SP: &str = "bpipe:vanguardSp";

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match s.id.as_str() {
        "skchr_bpipe_2" => {
            s.kind = instant_kind(s.charges);
            s.attack.enabled = true;
            s.attack.attack_scale = Some(n(bb, "atk_scale", 1.45));
            s.attack.hits = Some(2);
        }
        "skchr_bpipe_3" => {
            attack_bonus(s, bb);
            push_mod(&mut s.mods, "defPct", n(bb, "def", 0.));
            push_mod(&mut s.mods, "blockCnt", n(bb, "block_cnt", 1.));
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            s.attack.hits = Some(3);
        }
        _ => {
            attack_bonus(s, bb);
            push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
        }
    }
    let talents = &d["talents"];
    let trait_bb = &d["traitBb"];
    u.talents.push(Talent::RosterValue {
        key: VANGUARD_SP,
        value: n(&talents[1]["bb"], "sp", 6.),
        covers: |_, _, profession| profession == "PIONEER",
    });
    u.kit_config = Some(std::sync::Arc::new(Bagpipe {
        chance: n(&talents[0]["bb"], "prob", 0.25),
        talent_scale: n(&talents[0]["bb"], "atk_scale", 1.3),
        low_hp: n(trait_bb, "hp_ratio", 0.),
        low_hp_scale: n(trait_bb, "atk_scale", 0.),
        landed_sp: n(&talents[1]["bb"], "bpipe_e_2[locate].sp", 0.),
    }));
    u.install_owned_hooks = Some(install_bagpipe);
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(sp) = b.roster_value(i, VANGUARD_SP) {
            b.gain_skill_points(i, sp, SpSource::Init, SpGainOptions::default());
        }
    });
}

fn install_bagpipe(b: &mut Battle, owner: usize) {
    let cfg = *b.actors()[owner].unit_config::<Bagpipe>().unwrap();
    let h = b.hooks_mut();
    h.on_damage_calculate.from_unit(owner, 0, false, |b, i, target, hit| {
        let Some(cast) = hit.attack() else { return };
        if hit.tags.contains(&EXTRA) {
            return;
        }
        let c = *b.actors()[i].unit_config::<Bagpipe>().unwrap();
        if b.rng_draw() >= c.chance {
            return;
        }
        hit.amount *= c.talent_scale;
        let mut others = b.unsorted_range_targets(i);
        others.retain(|&j| j != target);
        b.sort_enemy_targets(i, &mut others, None);
        let Some(&other) = others.first() else {
            return;
        };
        let amount = b.actors()[i].attack() * c.talent_scale;
        let mut extra = cast.damage(
            DamageType::Phys, amount,
            hit.path,
            AttackType::Normal,
        );
        extra.is_skill = hit.is_skill;
        extra.tags = vec![EXTRA];
        b.deal_damage(other, extra);
    });
    if cfg.landed_sp > 0. {
        h.on_located.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let sp = b.actors()[i].unit_config::<Bagpipe>().unwrap().landed_sp;
                b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
            }
        });
    }
    if cfg.low_hp > 0. && cfg.low_hp_scale > 0. {
        h.on_damage_calculate.from_unit(owner, 0, false, |b, i, target, hit| {
            let c = b.actors()[i].unit_config::<Bagpipe>().unwrap();
            let enemy = &b.actors()[target];
            if enemy.is_enemy() && enemy.hp_ratio() <= c.low_hp {
                hit.amount *= c.low_hp_scale;
            }
        });
    }
}
