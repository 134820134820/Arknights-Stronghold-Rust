use super::*;

#[derive(Debug)]
pub(super) struct Params {
    skills: [Value; 2],
    rebirth: f64,
    res: f64,
    killer: Value,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skills: ["ironsandstorm", "armorpiercing"].map(|key| input.skill(key).clone()),
        rebirth: input.talent_or("reborn.duration", 0.),
        res: input.talent_or("enhance.magic_resistance", 0.),
        killer: json!({
            "defFlat": input.talent_or("enhance.def", 0.),
            "atkFlat": input.talent_or("enhance.atk", 0.),
            "batPct": input.talent_or("enhance.base_attack_time", 0.),
            "moveFlat": input.talent_or("enhance.move_speed", 0.),
        }),
    }
}

#[derive(Debug, Default)]
struct Warden {
    reborn: bool,
    killer: bool,
    power: bool,
    attacks: u32,
}

fn finish(actor: &mut Actor, p: &Params) {
    let state = actor.content_mut().get_mut::<Warden>().unwrap();
    state.killer = true;
    state.attacks = 0;
    actor.set_enemy_attack_form(DamageType::Phys, true);
    actor.remove("ab:warden");
    let mut mods = p.killer.clone();
    let bat = actor.enemy_definition().unwrap().bat;
    mods["batPct"] = json!(num(&mods, "batPct", 0.) / bat);
    let mut buff = Buff::new("ab:killer", mods);
    buff.persist = true;
    actor.put(buff);
    actor.finish_enemy_rebirth(1.);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        actor.set_enemy_attack_form(DamageType::Arts, false);
        actor.content_mut().insert(Warden::default());
        let mut buff = Buff::new(
            "ab:warden",
            json!({"resFlat": ability.config::<Params>().unwrap().res}),
        );
        buff.persist = true;
        actor.put(buff);
    }),
    before_attack: Some(|battle, i, ability| {
        let state = battle
            .actor_mut(i)
            .content_mut()
            .get_mut::<Warden>()
            .unwrap();
        let skill = &ability.config::<Params>().unwrap().skills[usize::from(state.killer)];
        let sp = num(skill, "spCost", 0.);
        let n = if sp > 0. { sp + 1. } else { 3. };
        state.power = !skill.is_null() && (state.attacks + 1) as f64 % n == 0.;
    }),
    hit_out: Some(|battle, i, _, ability, event| {
        let state = battle.actors()[i].content().get::<Warden>().unwrap();
        if state.killer && state.power && event.is_attack {
            let bb = &ability.config::<Params>().unwrap().skills[1]["bb"];
            event.def_ignore_pct = (event.def_ignore_pct + num(bb, "def_penetrate", 0.)).min(1.);
        }
    }),
    dealt: Some(|battle, i, j, ability, _, _| {
        let actor = &battle.actors()[i];
        let state = actor.content().get::<Warden>().unwrap();
        if !state.killer || !state.power {
            return;
        }
        let bb = &ability.config::<Params>().unwrap().skills[1]["bb"];
        let times = num(bb, "times", 1.).clamp(0., 12.).ceil() as usize;
        for _ in 1..times {
            if !battle.actors()[j].is_alive() {
                break;
            }
            let mut hit = DamageEvent::new(Some(i), DamageType::Phys, battle.actors()[i].attack());
            hit.def_ignore_pct = num(bb, "def_penetrate", 0.);
            hit.is_skill = true;
            hit.tags = vec!["enemyAbility", "armorPiercing"];
            battle.deal_damage(j, hit);
        }
    }),
    after_attack: Some(|battle, i, ability, locks| {
        let state = battle
            .actor_mut(i)
            .content_mut()
            .get_mut::<Warden>()
            .unwrap();
        state.attacks += 1;
        if !state.power || state.killer {
            return;
        }
        let radius = battle.actors()[i].enemy_definition().unwrap().range_radius;
        let mut targets = battle.enemy_skill_targets(i, if radius > 0. { radius } else { 2. });
        for &(j, _) in locks {
            if !targets.contains(&j) {
                targets.insert(0, j);
            }
        }
        let bb = &ability.config::<Params>().unwrap().skills[0]["bb"];
        let duration = num(bb, "stun", 0.);
        for j in targets.into_iter().take(num(bb, "max_target", 1.) as usize) {
            if duration > 0. && battle.actors()[j].is_alive() {
                battle.status(i, j, Status::Stun, duration);
            }
        }
    }),
    prevent_death: Some(|battle, i, ability| {
        let state = battle
            .actor_mut(i)
            .content_mut()
            .get_mut::<Warden>()
            .unwrap();
        if state.reborn {
            return false;
        }
        state.reborn = true;
        confinement::free_all_prisoners(battle);
        let p = ability.config::<Params>().unwrap();
        start_rebirth(battle, i, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle.actor_mut(i), p);
        }
        true
    }),
    buff_expired: Some(|battle, i, ability, key| {
        if key == "ab:reborn" && battle.actors()[i].is_alive() {
            finish(battle.actor_mut(i), ability.config::<Params>().unwrap());
        }
    }),
    ..Hooks::EMPTY
};
