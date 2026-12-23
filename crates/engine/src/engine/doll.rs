//! 傀儡师 trait: a fatal hit swaps in the substitute, with a 1 s switching animation each way.
use super::hooks::Hooks;
use super::*;

pub(super) const SWITCH: &str = "trait:dollSwitching";
pub(super) const SUBSTITUTE: &str = "trait:substitute";
const WINDOW: f64 = 1.0;
#[derive(Debug, Default)]
struct EnteringDoll(bool);

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_fatal.on(-100, false, |b, i, _, _, prevented| {
        if !*prevented {
            *prevented = b.actors[i].has_doll_buff(SWITCH) || b.enter_doll(i);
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
        let unit = &mut self.actors[i];
        unit.fields.buffs.retain(|b| !b.catalogue_status);
        let mut window = Buff::new(SWITCH, Value::Null);
        window.left = WINDOW;
        window.flags = json!({"invulnerable":true,"noSp":true,"noHeal":true,"healFree":true,"isolated":true,"disarm":true});
        unit.put(window);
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
        self.actors[i].set_full();
        if key == SUBSTITUTE {
            self.notify_doll_swap(i, false);
        }
    }
}
