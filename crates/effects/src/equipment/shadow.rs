// Lent item copies: their stat buffs and live-layer supplements.
use super::*;
use simcore_engine::engine::{Battle, Buff, hooks::Watch};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[derive(Clone, Debug, Default)]
pub(super) struct ItemScope(Option<Rc<RefCell<ScopeState>>>);

type Undo = Box<dyn FnOnce(&mut Battle)>;

#[derive(Default)]
struct ScopeState {
    disposed: bool,
    buffs: Vec<(usize, String)>,
    undo: Vec<Undo>,
}

impl std::fmt::Debug for ScopeState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopeState")
            .field("disposed", &self.disposed)
            .field("buffs", &self.buffs)
            .finish()
    }
}

impl ItemScope {
    fn loan() -> Self {
        Self(Some(Rc::default()))
    }

    pub(super) fn on_dispose(&self, action: impl FnOnce(&mut Battle) + 'static) {
        if let Some(state) = &self.0 {
            state.borrow_mut().undo.push(Box::new(action));
        }
    }

    pub(super) fn every(
        &self,
        battle: &mut Battle,
        owner: usize,
        interval: f64,
        immediate: bool,
        mut tick: impl FnMut(&mut Battle, &Self) + 'static,
    ) {
        let scope = self.clone();
        battle.every_owned_effect(owner, interval, immediate, move |battle| {
            if scope
                .0
                .as_ref()
                .is_some_and(|state| state.borrow().disposed)
            {
                return false;
            }
            tick(battle, &scope);
            true
        });
    }

    /// `Battle::hold_block_aura_on` for as long as the item is worn.
    pub(super) fn hold(
        &self,
        battle: &mut Battle,
        owner: usize,
        refresh: impl Fn(&mut Battle, &Self) + 'static,
    ) {
        let scope = self.clone();
        battle.hold_block_aura_on(owner, Watch::ANYONE, move |battle| {
            if scope.0.as_ref().is_none_or(|state| !state.borrow().disposed) {
                refresh(battle, &scope);
            }
        });
    }

    pub(super) fn track(&self, target: usize, key: &str) {
        if let Some(state) = &self.0 {
            let mut state = state.borrow_mut();
            if !state
                .buffs
                .iter()
                .any(|(unit, existing)| *unit == target && existing == key)
            {
                state.buffs.push((target, key.into()));
            }
        }
    }

    pub(super) fn buff(&self, battle: &mut Battle, target: usize, buff: Buff) {
        self.track(target, &buff.key);
        battle.actor_mut(target).put(buff);
    }

    fn dispose(&self, battle: &mut Battle) {
        let Some(state) = &self.0 else { return };
        let mut state = state.borrow_mut();
        state.disposed = true;
        let buffs = std::mem::take(&mut state.buffs);
        let undo = std::mem::take(&mut state.undo);
        drop(state);
        for (target, key) in buffs {
            battle.actor_mut(target).remove(&key);
        }
        for action in undo {
            action(battle);
        }
    }
}

type Start = fn(&mut Battle, usize, &str, &Value, &ItemScope);

const SUPPLEMENT: &str = "act3autochess_equip_acarm131_global_buff";
const GLOVE: &str = "act3autochess_equip_acarm132_global_buff";
const BREATH: &str = "act3autochess_equip_acarm138_global_buff";

#[derive(Debug)]
pub(crate) struct ShadowItem {
    tag: String,
    stats: Vec<EffectBuff>,
    reactions: Vec<(&'static str, Value)>,
    field_listeners: ShadowListeners,
    seat_listeners: ShadowListeners,
    timers: Vec<(Start, Value)>,
    tracks: Vec<String>,
    revive: bool,
    hammers: Vec<(attributes::HammerKind, Value)>,
    damage: Vec<DamageProc>,
}

#[derive(Debug, Default)]
struct ShadowListeners {
    buffs: Vec<(Handler, String, Value)>,
    behavior: Option<(Behavior, Option<Value>)>,
}

impl ShadowListeners {
    fn lend(
        &self,
        effects: &mut PlayerEffects,
        unit: usize,
        tag: &str,
        installed: &mut Vec<EffectBuff>,
    ) -> Option<HookLease> {
        if self.buffs.is_empty() && self.behavior.is_none() {
            return None;
        }
        Some(effects.lease_hooks(|effects| {
            let roster_len = effects.buffs.len();
            effects
                .buffs
                .resize_with(roster_len.max(unit + 1), Vec::new);
            let start = effects.buffs[unit].len();
            for (apply, key, p) in &self.buffs {
                apply(unit, tag, key, p, effects);
            }
            if let Some((apply, p)) = &self.behavior {
                apply(unit, p.as_ref(), effects);
            }
            installed.extend(effects.buffs[unit].drain(start..));
            effects.buffs.truncate(roster_len);
        }))
    }
}

#[derive(Debug, Default)]
struct ShadowGrants {
    grants: BTreeMap<(usize, String), ShadowGrant>,
    sequence: u64,
}

#[derive(Debug)]
struct ShadowGrant {
    sequence: u64,
    field_lease: Option<HookLease>,
    seat_lease: Option<HookLease>,
    scope: ItemScope,
}

impl ShadowItem {
    pub(crate) fn read(id: &str, item: &Value) -> Result<Option<Self>, String> {
        let tier = number(&item["tier"]).or_else(|| id.split('_').nth(2)?.parse().ok());
        if !enabled(&item["active"]) || tier.is_none_or(|tier| tier > 6.) {
            return Ok(None);
        }
        // Only the effects that can be taken back when the loan ends.
        if !matches!(
            s(&item["behavior"]),
            "" | "eff_acarm117"
                | "eff_acarm118"
                | "eff_acarm131"
                | "eff_acgarm131"
                | "eff_acarm063"
                | "eff_acarm119"
                | "eff_acarm064"
                | "eff_acarm055"
                | "eff_acarm062"
                | "eff_acarm051"
                | "eff_acarm061"
                | "eff_acarm040"
                | "eff_acarm049"
                | "eff_acarm067"
                | "eff_acarm068"
                | "eff_acarm140"
                | "eff_acarm155"
        ) {
            return Err(unsupported("shadow equipment", id));
        }
        let special = behavior(s(&item["behavior"]));
        let mut result = Self {
            tag: format!("item:{id}@lend"),
            stats: Vec::new(),
            reactions: Vec::new(),
            field_listeners: ShadowListeners::default(),
            seat_listeners: ShadowListeners::default(),
            timers: Vec::new(),
            tracks: Vec::new(),
            revive: item["behavior"] == "eff_acarm068",
            hammers: Vec::new(),
            damage: Vec::new(),
        };
        let behavior = special.and_then(|(bb, apply)| {
            let p = params(&item["buffs"], bb);
            if item["behavior"] == "eff_acarm062" {
                result.damage.extend(acarm062::params(p));
                None
            } else {
                Some((apply, p.cloned()))
            }
        });
        if matches!(
            s(&item["behavior"]),
            "eff_acarm063"
                | "eff_acarm119"
                | "eff_acarm055"
                | "eff_acarm051"
                | "eff_acarm067"
                | "eff_acarm068"
                | "eff_acarm064"
                | "eff_acarm061"
                | "eff_acarm040"
                | "eff_acarm049"
        ) {
            result.seat_listeners.behavior = behavior;
        } else {
            result.field_listeners.behavior = behavior;
        }
        for row in list(&item["buffs"]) {
            let key = s(&row["bbKey"]);
            if key == "silence_attachment" {
                let duration = n(&row["p"]["silence"]);
                if duration > 0. {
                    result.damage.push(DamageProc::Silence(duration));
                }
            }
            if let Some(kind) = attributes::HammerKind::read(key) {
                result.hammers.push((kind, row["p"].clone()));
                continue;
            }
            let timer: Option<Start> = match key {
                "periodic_damage" => Some(chess_item_1_05_e_a::lend),
                "act3autochess_equip_acarm136_ability" => Some(chess_item_2_09_e_a::lend),
                "act2autochess_equip_acarm121_ability" => Some(attributes::lend_side),
                "act3autochess_equip_acarm141_global_buff" => Some(chess_item_5_08_e_a::lend),
                "act3autochess_equip_acarm147_global_buff" => Some(acarm147::lend),
                "act3autochess_equip_acarm137_global_buff" => Some(acarm137::lend),
                "act3autochess_equip_acarm153_global_buff" => Some(chess_item_6_09_e_a::lend),
                "act1autochess_equip_acarm079_global_buff" => Some(attributes::lend_ultimate_hammer),
                _ => None,
            };
            if let Some(start) = timer {
                result.timers.push((start, row["p"].clone()));
                continue;
            }
            match key {
                "" => {}
                SUPPLEMENT => result.reactions.push((SUPPLEMENT, row["p"].clone())),
                GLOVE => result.reactions.push((GLOVE, row["p"].clone())),
                BREATH => result.reactions.push((BREATH, row["p"].clone())),
                "attr_common_global_buff"
                | "act1autochess_equip_acarm056_global_buff"
                | "act1autochess_equip_acarm050_global_buff"
                | "magic_penetrate_global_buff"
                | "act1autochess_equip_acarm054_global_buff" => {
                    let mods = attributes::stat_mods(&row["p"]);
                    if !mods.is_empty() {
                        push(
                            &mut result.stats,
                            format!("{}:stat:{key}", result.tag),
                            mods,
                        );
                    }
                }
                "act3autochess_equip_acarm126_global_buff"
                | "act3autochess_equip_acarm127_global_buff" => {
                    let mut scratch = PlayerEffects {
                        buffs: vec![Vec::new()],
                        ..PlayerEffects::default()
                    };
                    let apply = lookup(key).ok_or_else(|| unsupported("shadow equipment", id))?;
                    apply(0, &result.tag, key, &row["p"], &mut scratch);
                    result.stats.append(&mut scratch.buffs[0]);
                }
                "act3autochess_equip_acarm133_global_buff" => {
                    result.damage.extend(chess_item_3_14_e_a::params(&row["p"]));
                }
                "act3autochess_equip_acarm134_ability"
                | "act3autochess_equip_acarm144_global_buff"
                | "act3autochess_equip_acarm145_ability"
                | "act3autochess_equip_acarm145_global_buff"
                | "act3autochess_equip_acarm148_global_buff"
                | "act3autochess_equip_acarm148_ability"
                | "act3autochess_equip_acarm149_global_buff"
                | "act3autochess_equip_acarm150_global_buff"
                | "act3autochess_equip_acarm151_ability"
                | "act3autochess_equip_acarm152_global_buff"
                | "act3autochess_equip_acarm154_global_buff"
                | "act3autochess_equip_acarm156_global_buff"
                | "act3autochess_equip_acarm158_global_buff"
                | "act1autochess_equip_acarm059_global_buff"
                | "act3autochess_equip_acarm143_ability"
                | "act1vautochess_equip_acarm024_global_buff"
                | "act1autochess_equip_acarm049_global_buff"
                | "silence_attachment" => {
                    let apply = lookup(key).ok_or_else(|| unsupported("shadow equipment", id))?;
                    let listeners = if matches!(
                        key,
                        "act3autochess_equip_acarm134_ability"
                            | "act1autochess_equip_acarm059_global_buff"
                            | "act3autochess_equip_acarm143_ability"
                            | "act1vautochess_equip_acarm024_global_buff"
                            | "act1autochess_equip_acarm049_global_buff"
                            | "silence_attachment"
                            | "act3autochess_equip_acarm144_global_buff"
                            | "act3autochess_equip_acarm145_ability"
                            | "act3autochess_equip_acarm145_global_buff"
                            | "act3autochess_equip_acarm148_global_buff"
                            | "act3autochess_equip_acarm148_ability"
                            | "act3autochess_equip_acarm149_global_buff"
                            | "act3autochess_equip_acarm150_global_buff"
                            | "act3autochess_equip_acarm151_ability"
                            | "act3autochess_equip_acarm152_global_buff"
                            | "act3autochess_equip_acarm154_global_buff"
                            | "act3autochess_equip_acarm156_global_buff"
                            | "act3autochess_equip_acarm158_global_buff"
                    ) {
                        &mut result.seat_listeners
                    } else {
                        &mut result.field_listeners
                    };
                    listeners.buffs.push((apply, key.into(), row["p"].clone()));
                    match key {
                        "act1vautochess_equip_acarm024_global_buff" => {
                            result.tracks.push(format!("{}:stacks", result.tag));
                        }
                        "act3autochess_equip_acarm149_global_buff" => {
                            result.tracks.push(format!("{}:kine", result.tag));
                        }
                        "act1autochess_equip_acarm049_global_buff" => {
                            result
                                .timers
                                .push((chess_item_3_05_e_a::lend, row["p"].clone()));
                        }
                        _ => {}
                    }
                }
                _ if special.is_some_and(|(bb, _)| key == bb) => {}
                _ => return Err(unsupported("shadow equipment", id)),
            }
        }
        Ok(Some(result))
    }

    pub(crate) fn lend(&self, b: &mut Battle, target: usize, duration: f64) {
        let Some((_, local)) = b.owner_effects(target) else {
            return;
        };
        let seat = b.field_slot(target);
        let key = (target, self.tag.clone());
        let grants = b.effects_mut().state.get_or_default::<ShadowGrants>();
        grants.sequence += 1;
        let sequence = grants.sequence;
        if let Some(grant) = grants.grants.get_mut(&key) {
            grant.sequence = sequence;
        } else {
            let scope = ItemScope::loan();
            let mut installed = Vec::new();
            let field_lease =
                self.field_listeners
                    .lend(b.effects_mut(), target, &self.tag, &mut installed);
            let effects = b.field_effects_mut(seat);
            let seat_lease = self
                .seat_listeners
                .lend(effects, local, &self.tag, &mut installed);
            if self.revive {
                effects.sort_hooks_by_key::<ReviveOnExit, _>(|hook| {
                    std::cmp::Reverse(hook.priority())
                });
            }
            b.effects_mut()
                .state
                .get_or_default::<ShadowGrants>()
                .grants
                .insert(
                    key.clone(),
                    ShadowGrant {
                        sequence,
                        field_lease,
                        seat_lease,
                        scope: scope.clone(),
                    },
                );
            for f in self.stats.iter().chain(&installed) {
                let mut buff = Buff::new(&f.key, f.mods.clone());
                buff.flags = f.flags.clone();
                buff.persist = true;
                scope.buff(b, target, buff);
            }
            for key in &self.tracks {
                scope.track(target, key);
            }
            for (start, p) in &self.timers {
                start(b, target, &self.tag, p, &scope);
            }
            for (kind, p) in &self.hammers {
                attributes::lend_hammer(b, target, *kind, p, &scope);
            }
            for &proc in &self.damage {
                if let Some(hook) = proc.register(b, target) {
                    scope.on_dispose(move |_| hook.remove());
                }
            }
            for (kind, p) in &self.reactions {
                match *kind {
                    SUPPLEMENT => {
                        if let Some(hook) = acarm131::lend(b, target, &self.tag, p) {
                            scope.on_dispose(move |_| hook.remove());
                        }
                    }
                    GLOVE => chess_item_2_10_e_a::lend(b, target, &self.tag, p),
                    BREATH => acarm138::lend(b, target, &self.tag, p),
                    _ => unreachable!(),
                }
            }
        }
        let reactions: Vec<_> = self.reactions.iter().map(|(kind, _)| *kind).collect();
        b.after_effect(duration, false, move |b| {
            let grants = &mut b
                .effects_mut()
                .state
                .get_or_default::<ShadowGrants>()
                .grants;
            if !grants
                .get(&key)
                .is_some_and(|grant| grant.sequence == sequence)
            {
                return;
            }
            let Some(grant) = grants.remove(&key) else {
                return;
            };
            if let Some(lease) = grant.field_lease {
                b.effects_mut().unload_hooks(lease);
            }
            if let Some(lease) = grant.seat_lease {
                b.field_effects_mut(seat).unload_hooks(lease);
            }
            grant.scope.dispose(b);
            for kind in reactions {
                match kind {
                    SUPPLEMENT => acarm131::dispose(local, &key.1, b.field_effects_mut(seat)),
                    GLOVE => chess_item_2_10_e_a::dispose(b, target, &key.1),
                    BREATH => acarm138::dispose(b, target, &key.1),
                    _ => unreachable!(),
                }
            }
        });
    }
}
