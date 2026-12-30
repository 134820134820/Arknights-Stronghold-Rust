use super::hooks::{Fatal, Hooks, fatal_order};
use super::*;

pub(super) const SWITCH: &str = "trait:dollSwitching";
pub(super) const SUBSTITUTE: &str = "trait:substitute";
const WINDOW: f64 = 1.0;
#[derive(Debug, Default)]
struct EnteringDoll(bool);

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_fatal.on(fatal_order::TALENT, false, |b, i, _, _, outcome| {
        if outcome.is_lethal() && b.enter_doll(i) {
            *outcome = Fatal::Averted;
        }
    });
    hooks.on_before_status.on(0, false, |b, _, i, event| {
        if b.actors[i].has_doll_buff(SWITCH)
            && matches!(event.status.key(), "stun" | "freeze" | "sleep")
        {
            event.cancel = true;
        }
    });
}

impl Actor {
    pub(super) fn substitute_hits_fly(&self) -> bool {
        self.op
            .as_ref()
            .and_then(|op| op.profile.doll)
            .is_some_and(|doll| doll.hits_fly)
            && self.has_doll_buff(SUBSTITUTE)
    }

    fn has_doll_buff(&self, key: &str) -> bool {
        self.op.as_ref().is_some_and(|op| op.profile.doll.is_some())
            && self.buffs.iter().any(|b| b.key == key)
    }
}

impl Battle {
    /// Switching form clears temporary effects and reapplies global buffs.
    pub fn shed_effects(&mut self, i: usize, keep: &[&str]) {
        let gone: Vec<_> = self.actors[i]
            .buffs
            .iter()
            .filter(|b| {
                (b.catalogue_status || !b.persist && b.left.is_finite())
                    && !keep.contains(&b.key.as_str())
                    && !b.key.starts_with("terrain:")
            })
            .map(|b| b.seq)
            .collect();
        for seq in gone {
            self.actors[i].remove_by_seq(seq);
        }
        self.renew_global_buffs(i);
    }

    pub fn renew_global_buffs(&mut self, i: usize) {
        self.grant_exit_sp(i);
        self.on_global_buffs_renewed(i);
    }

    fn start_doll_window(&mut self, i: usize) {
        if self.actors[i].active
            && self.actors[i]
                .op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|s| s.kind != SkillKind::Passive)
        {
            self.end_skill(i);
        }
        self.shed_effects(i, &[SUBSTITUTE]);
        let unit = &mut self.actors[i];
        let mut window = Buff::new(SWITCH, Value::Null);
        window.left = WINDOW;
        window.flags = json!({"invulnerable":true,"undeadable":true,"noSp":true,"noHeal":true,"healFree":true,"isolated":true,"disarm":true});
        unit.put(window);
        unit.clear_skill_points();
    }

    /// Direct switches from authored skills share the fatal-hit implementation.
    pub fn enter_doll(&mut self, i: usize) -> bool {
        let a = &self.actors[i];
        let Some(profile) = a.op.as_ref().and_then(|c| c.profile.doll) else {
            return false;
        };
        if !a.alive
            || a.removed
            || a.has_doll_buff(SUBSTITUTE)
            || a.content
                .get::<EnteringDoll>()
                .is_some_and(|entering| entering.0)
        {
            return false;
        }
        // Ending a skill can synchronously request another switch before the buff is attached.
        self.actors[i]
            .fields
            .content
            .get_or_default::<EnteringDoll>()
            .0 = true;
        self.start_doll_window(i);
        let a = &mut self.actors[i];
        let mut mods = json!({"blockCnt":-99});
        if profile.token_hp > 0. {
            let mul = (profile.token_hp / a.base.hp.max(1.)).max(0.05);
            if mul != 1. {
                mods["hpMul"] = json!(mul);
            }
        }
        let mut doll = Buff::new(SUBSTITUTE, mods);
        doll.left = WINDOW + profile.duration;
        doll.flags = if profile.no_attack {
            json!({"noSp":true,"disarm":true,"silence":true})
        } else {
            json!({"noSp":true})
        };
        a.put(doll);
        a.fields.content.get_or_default::<EnteringDoll>().0 = false;
        self.release_held(i);
        self.actors[i].set_full();
        self.notify_doll_swap(i, true);
        true
    }

    pub(super) fn doll_buff_expired(&mut self, i: usize, key: &str) {
        if !self.actors[i].alive || self.actors[i].removed {
            return;
        }
        if key == SUBSTITUTE {
            self.start_doll_window(i);
        }
        if key == SWITCH {
            self.shed_effects(i, &[SUBSTITUTE]);
        }
        self.actors[i].set_full();
        if key == SUBSTITUTE {
            self.notify_doll_swap(i, false);
        }
    }
}
