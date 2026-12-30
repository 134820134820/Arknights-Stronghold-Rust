use super::*;
use simcore_engine::engine::StatusEvent;

const GRENADE_SCALE: f64 = 0.26;

#[derive(Clone, Debug)]
pub(super) struct Params {
    ratio: f64,
    attack: f64,
    defense_down: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        ratio: input.talent_or("atkup.hp_ratio", 0.5),
        attack: input.talent_or("atkup.atk", 0.),
        defense_down: -input.talent_or("defdown.def", 0.),
    }
}

fn reduce_defense(battle: &mut Battle, source: Option<usize>, j: usize, amount: f64) {
    if amount != 0. && battle.actors()[j].is_alive() {
        let mut event = StatusEvent::new(Status::DefDown, 5.);
        event.value = Some(amount);
        // a multiplier, ranked by its signed value
        event.group = Some("skulsr:defDown");
        event.rank = Some(-amount);
        battle.apply_status(source, j, event);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    prepare_strike: Some(|_, _, _, _, profile| {
        if profile.ranged {
            profile.attack_scale = GRENADE_SCALE;
        }
    }),
    splash: Some(|b, shot, kind, ability| {
        let down = ability.config::<Params>().unwrap().defense_down;
        for j in flking::around(b, shot) {
            helpers::shell_hit(b, shot, j, kind, AttackType::Splash);
            reduce_defense(b, shot.source(b), j, down);
        }
    }),
    on_landing: Some(|b, shot, _, ability| {
        if shot.is_ranged() && let Some(j) = shot.main_target() {
            reduce_defense(b, shot.source(b), j, ability.config::<Params>().unwrap().defense_down);
        }
    }),
    spawn: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        helpers::low_hp_buff(battle, i, p.ratio, "atkPct", p.attack);
        helpers::low_hp_mode(battle, i, p.ratio);
    }),
    ..Hooks::EMPTY
};
