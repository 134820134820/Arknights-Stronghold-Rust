use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, HealOptions};
pub(super) const SKILLS: &[&str] = &["skchr_monstr_1", "skchr_monstr_2", "skchr_monstr_3"];
const PIECE: &str = "token_10050_monstr_prosts";
const UNDEAD: &str = "skill:monstr:undead";
#[derive(Clone, Copy, Debug)]
struct Medic {
    mode: usize,
    count: usize,
    step: f64,
    extra: usize,
    s1_count: usize,
    heal: f64,
    atk: f64,
    speed: f64,
    duration: f64,
    talent_scale: f64,
    bleed: f64,
}
#[derive(Clone, Copy, Debug)]
struct Prosthesis {
    dps: f64,
    respawn: f64,
}
#[derive(Default, Debug)]
struct Return {
    home: Option<((i32, i32), String)>,
    fatal: bool,
    bleed: Beat,
}
fn state(b: &mut Battle, i: usize) -> &mut Return {
    b.actor_mut(i).content_mut().get_or_default::<Return>()
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let s = &d["skill"];
    let bb = &s["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"];
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))? + 1;
    u.profile.heal_chain = None;
    u.profile.heal_count = 1;
    let count = n(tb, "attack@chain.max_target", 3.).max(1.) as usize;
    let c = Medic {
        mode,
        count,
        step: n(tb, "attack@chain.atk_scale", 0.75),
        extra: n(&t[0]["bb"], "attack@chain.extra_cnt", 0.).max(0.) as usize,
        s1_count: n(bb, "chain.max_target", count as f64).max(1.) as usize,
        heal: if mode == 3 {
            n(bb, "attack@heal_scale", 0.5)
        } else {
            n(bb, "heal_scale", 1.)
        },
        atk: n(&t[0]["bb"], "atk", 0.),
        speed: n(&t[1]["bb"], "attack_speed", 0.),
        duration: n(&t[1]["bb"], "buff_duration", 0.),
        talent_scale: n(bb, "talent_scale", 1.),
        bleed: n(bb, "damage_per_second", 0.),
    };
    k.attack.enabled = true;
    match mode {
        1 => {
            k.kind = instant_kind(k.charges);
            k.attack.heal_scale = Some(c.heal);
        }
        2 => {
            k.kind = SkillKind::Duration;
        }
        _ => {
            k.kind = SkillKind::Duration;
            attack_bonus(k, bb);
            for (key, v) in [
                (
                    "batPct",
                    bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
                ),
                ("blockCnt", n(bb, "block_cnt", 0.)),
                ("hpFlat", n(bb, "max_hp", 0.)),
            ] {
                push_mod(&mut k.mods, key, v);
            }
            k.range = grid(&s["rangeGrid"]);
            k.attack.damage = Some(DamageType::True);
            k.attack.hit_all_blocked = Some(true);
            k.attack.projectile = Some(Projectile::None);
            u.profile.ground_only = true;
        }
    }
    u.kit_config = Some(std::sync::Arc::new(c));
    u.board_token = Some(prosts_kit);
    Ok(())
}
fn prosts_kit(_: &UnitContent, u: &mut UnitContent, d: &Value) -> Result<bool, String> {
    if u.id != PIECE {
        return Ok(false);
    }
    u.skill = None;
    u.profile.no_attack = true;
    u.kit_config = Some(std::sync::Arc::new(Prosthesis {
        dps: n(&d["traitBb"], "damage_per_second", 80.),
        respawn: u.stats.respawn_time,
    }));
    Ok(true)
}
fn mine(b: &Battle, i: usize, j: usize) -> bool {
    b.actors()[j].summon_owner() == Some(i) && b.actors()[j].unit_config::<Prosthesis>().is_some()
}
fn standing(b: &Battle, i: usize, in_range: bool) -> Option<usize> {
    b.ally_indices()
        .find(|&j| mine(b, i, j) && b.actors()[j].alive && (!in_range || b.in_current_range(i, j)))
}
fn chain_from(
    b: &mut Battle,
    i: usize,
    j: usize,
    mut amount: f64,
    count: usize,
    main_done: bool,
    self_free: bool,
    c: Medic,
) -> Vec<usize> {
    const HEAL: HealOptions = HealOptions {
        regen: false,
        self_heal: false,
        ignore_heal_free: true,
        tags: None,
    };
    if !main_done {
        b.heal_with_options(i, j, amount, HEAL);
    }
    let free = |b: &Battle, j| mine(b, i, j) || (self_free && j == i);
    let mut counted = usize::from(!free(b, j));
    let mut calm = if counted == 0 { 1 + c.extra } else { 0 };
    let mut from = j;
    let mut seen = vec![j];
    while counted < count {
        let Some(next) = b.next_heal(i, from, &seen) else {
            break;
        };
        seen.push(next);
        if calm > 0 {
            calm -= 1;
        } else {
            amount *= c.step;
        }
        b.heal_with_options(i, next, amount, HEAL);
        if free(b, next) {
            calm = 1 + c.extra;
        } else {
            counted += 1;
        }
        from = next;
    }
    seen
}
fn s2_can_attack(b: &mut Battle, i: usize) -> bool {
    if !b.actors()[i].active {
        return true;
    }
    let Some(j) = standing(b, i, true) else {
        return true;
    };
    if b.lowest_hp_ally_in_range(i).is_some() {
        return true;
    }
    // the heal at the reconstruct is the attack ability's cast (begin_attack: with a wind-up when
    // its timing is known, else at once)
    b.begin_attack(i, &[j]);
    false
}
fn atk_aura(b: &mut Battle, j: usize, value: f64) {
    let a = &b.actors()[j];
    let up = a.alive && !a.hidden;
    let (r, c) = a.tile();
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        "talent:monstr:prostsAtk",
        j,
        value,
        |b, t| {
            let x = &b.actors()[t];
            let (y, z) = x.tile();
            up && t != j
                && !x.is_enemy()
                && x.alive
                && !x.hidden
                && !x.is_device()
                && !x.is_isolated()
                && (y - r).abs() <= 1
                && (z - c).abs() <= 1
        },
        |_, _| json!({"atkPct":value}),
    );
}
fn start_bleeding(b: &mut Battle, j: usize, c: Prosthesis) {
    let seq = b.actors()[j].deployment();
    b.after_effect(1., false, move |b| {
        if !b.actors()[j].alive || b.actors()[j].deployment() != seq {
            return;
        }
        b.schedule_periodic(Cadence::immediate(0.1), Some(j), move |b| {
            if !b.actors()[j].alive || b.actors()[j].deployment() != seq {
                return false;
            }
            b.apply_skipped_loss(j, c.dps * 0.1, Some(j), &["monstr:prostsBleed"]);
            true
        });
    });
}
// S3 start: she takes the place of her standing token and remembers her own tile and facing.
fn move_out(b: &mut Battle, i: usize) {
    let home = (b.actors()[i].tile(), b.actors()[i].dir.clone());
    if let Some(j) = standing(b, i, false) {
        let tile = b.actors()[j].tile();
        b.withdraw_token(j);
        if b.move_redeploy(i, tile, false) {
            state(b, i).home = Some(home);
            state(b, i).bleed.reset();
            b.switch_attack_mode(i, 4);
            return;
        }
    }
    b.end_skill(i);
    b.add_skill_charge(i);
}
// S3 end: she returns to the remembered tile and facing.
fn return_home(b: &mut Battle, i: usize) {
    let s = state(b, i);
    s.fatal = false;
    let home = s.home.take();
    b.actor_mut(i).remove(UNDEAD);
    if let Some((p, dir)) = home.filter(|_| b.actors()[i].alive) {
        let old = b.actors()[i].dir.clone();
        b.face_direction(i, &dir);
        if !b.move_redeploy(i, p, true) {
            b.face_direction(i, &old);
        } else if b.actors()[i].hp() > 0. {
            let mut guard = Buff::new("monstr:s3-restore", Value::Null);
            guard.flags = json!({"undeadable":true});
            guard.left = 1.;
            b.actor_mut(i).put(guard);
        }
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, false, |b| {
        for j in b.initial_roster() {
            if b.actors()[j].unit_config::<Prosthesis>().is_none() {
                continue;
            }
            let Some(i) = b.actors()[j].summon_owner() else { continue };
            let mut v = Buff::new("monstr:prosts:abnormal", json!({"taunt":-1}));
            v.persist = true;
            v.flags = json!({"noHeal":true,"noBlock":true});
            let a = b.actor_mut(j);
            a.allow_heal_from(i);
            a.put(v);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Medic>().copied() {
            if c.atk > 0. {
                // The medic's talent sets up its prepared tokens at the owner's roster position.
                for token in b.initial_roster() {
                    if mine(b, i, token) {
                        b.hold_aura_on(token, Watch::ANYONE, move |b| atk_aura(b, token, c.atk));
                    }
                }
            }
            if c.mode == 2 {
                b.set_attack_action(i, s2_can_attack);
            }
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Prosthesis>().copied() {
            start_bleeding(b, i, c);
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Prosthesis>().copied() {
            b.respawn_hand_token_after(i, c.respawn);
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Medic>().is_some() {
            b.withdraw_owned_devices(i);
        }
    });
    h.on_heal.modifier(None, 0, |b, i, j, amt, opts| {
        let Some(i) = i else { return };
        let Some(c) = b.actors()[i].unit_config::<Medic>().copied() else {
            return;
        };
        if opts.regen || *amt <= 0. || b.actors()[j].is_enemy() || c.speed <= 0. || c.duration <= 0.
        {
            return;
        }
        let v = c.speed
            * if c.mode == 2 && b.actors()[i].active {
                c.talent_scale
            } else {
                1.
            };
        let shared = b.actors()[j].character_id() != Some("char_4179_monstr") && b.actors()[i].alive;
        for t in std::iter::once(j).chain(shared.then_some(i)) {
            b.apply_strongest(
                t,
                // one for each source
                &format!("talent:monstr:aspd:{}", i + 1),
                c.duration,
                v,
                json!({"aspd":v}),
                Some(i),
            );
        }
    });
    h.on_before_attack.on(10, false, |b, i, targets, _, p| {
        if p.damage == DamageType::Heal
            && b.actors()[i].active
            && b.actors()[i]
                .unit_config::<Medic>()
                .is_some_and(|c| c.mode == 2)
            && let Some(j) = standing(b, i, true)
        {
            *targets = vec![j];
        }
    });
    h.on_attack.on(0, false, |b, i, _, _, _| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Medic>().copied() else {
            return;
        };
        if !a.alive {
            return;
        }
        let atk = a.attack();
        let mul = a.mul(Attr::AtkScaleMul);
        let active = a.active;
        if active
            && c.mode == 3
            && a.content
                .get::<Return>()
                .is_some_and(|s| s.home.is_some() && !s.fatal)
        {
            chain_from(b, i, i, atk * c.heal * mul, c.count, false, true, c);
        }
    });
    // Select and heal the chain when the projectile arrives.
    h.on_attack_heal.on(0, false, |b, i, j, skill, amount, _| {
        let Some(c) = b.actors()[i].unit_config::<Medic>().copied() else {
            return;
        };
        let count = if skill && c.mode == 1 { c.s1_count } else { c.count };
        let healed = chain_from(b, i, j, amount, count, true, false, c);
        if !skill || c.mode != 2 {
            return;
        }
        for j in healed.into_iter().filter(|&j| mine(b, i, j)).collect::<Vec<_>>() {
            b.after_effect(0.6, false, move |b| {
                if b.actors()[i].alive && b.actors()[j].alive {
                    chain_from(b, i, j, b.actors()[i].attack(), c.count, false, false, c);
                }
            });
        }
    });
    h.on_before_skill_activate.on(0, false, |b, i, _, cancel| {
        if b.actors()[i]
            .unit_config::<Medic>()
            .is_some_and(|c| c.mode == 3)
            && standing(b, i, false).is_none()
        {
            *cancel = true;
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if b.actors()[i]
            .unit_config::<Medic>()
            .is_some_and(|c| c.mode == 3)
        {
            move_out(b, i);
        }
    });
    h.on_skill_tick.on_kit::<Medic>(|b, i, _| {
        if b.actors()[i]
            .content
            .get::<Return>()
            .is_some_and(|s| s.fatal)
        {
            b.end_skill(i);
        } else if b.actors()[i].content.get::<Return>().is_some_and(|s| s.home.is_some()) {
            let dt = b.dt();
            if state(b, i).bleed.at_frame_start(dt, Cadence::immediate(0.1)) {
                let c = b.actors()[i].unit_config::<Medic>().unwrap();
                b.apply_skipped_loss(i, c.bleed * 0.1, Some(i), &["monstr:meltdownBleed"]);
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Medic>()
            .is_some_and(|c| c.mode == 3)
        {
            return_home(b, i);
        }
    });
    h.on_fatal.on(fatal_order::SKILL, false, |b, i, _, _, outcome| {
        if !b.actors()[i]
            .unit_config::<Medic>()
            .is_some_and(|c| c.mode == 3)
        {
            return;
        }
        let a = &b.actors()[i];
        let Some(s) = a.content.get::<Return>() else {
            return;
        };
        if a.active && s.home.is_some() {
            outcome.hold();
            if !s.fatal {
                state(b, i).fatal = true;
                let mut v = Buff::new(UNDEAD, Value::Null);
                v.flags = json!({"undeadable":true,"untargetable":true,"noBlock":true,"healFree":true});
                b.actor_mut(i).put(v);
                b.release_held(i);
            }
        }
    });
}
