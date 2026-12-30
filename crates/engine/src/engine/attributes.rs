use super::Buff;
// Decode the public names once when a buff changes. Reads during stepping use numeric slots.
macro_rules! ids {
    ($name:ident, $table:ident, $($id:ident => $key:literal),+,) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(u8)]
        pub enum $name { $($id),+ }
        pub(super) const $table: &[&str] = &[$($key),+];
        impl $name {
            pub(super) fn decode(key:&str)->Option<Self>{
                match key { $($key => Some(Self::$id),)+ _ => None }
            }
        }
    };
}
ids!(Attr, MOD_KEYS,
    SpCostFlat => "spCostFlat",
    AtkFlat => "atkFlat",
    AtkPct => "atkPct",
    AtkFinal => "atkFinal",
    AtkMul => "atkMul",
    DefFlat => "defFlat",
    DefPct => "defPct",
    DefFinal => "defFinal",
    DefMul => "defMul",
    HpFlat => "hpFlat",
    HpPct => "hpPct",
    HpFinal => "hpFinal",
    HpMul => "hpMul",
    ResFlat => "resFlat",
    ResPct => "resPct",
    ResFinal => "resFinal",
    ResMul => "resMul",
    Aspd => "aspd",
    AspdPct => "aspdPct",
    AspdFinal => "aspdFinal",
    AspdMul => "aspdMul",
    BatFlat => "batFlat",
    BatPct => "batPct",
    BatFinal => "batFinal",
    BatMul => "batMul",
    BlockCnt => "blockCnt",
    BlockPct => "blockPct",
    BlockFinal => "blockFinal",
    BlockMul => "blockMul",
    BlockRadiusScale => "blockRadiusScale",
    RangeExtend => "rangeExtend",
    MaxTargets => "maxTargets",
    MassFlat => "massFlat",
    MassPct => "massPct",
    MassFinal => "massFinal",
    MassMul => "massMul",
    DodgePhys => "dodgePhys",
    DodgeArts => "dodgeArts",
    MoveFlat => "moveFlat",
    MovePct => "movePct",
    MoveFinal => "moveFinal",
    MoveMul => "moveMul",
    Taunt => "taunt",
    HpRegen => "hpRegen",
    HpRegenRatio => "hpRegenRatio",
    // Scales the flat and the by-max-HP regeneration together.
    HpRegenMul => "hpRegenMul",
    SpRecoveryFlat => "spRecoveryFlat",
    SpRecoveryPct => "spRecoveryPct",
    SpRecoveryFinal => "spRecoveryFinal",
    SpRecoveryMul => "spRecoveryMul",
    DefIgnoreFlat => "defIgnoreFlat",
    DefIgnorePct => "defIgnorePct",
    ResIgnoreFlat => "resIgnoreFlat",
    ResIgnorePct => "resIgnorePct",
    DmgDealtMul => "dmgDealtMul",
    PhysDealtMul => "physDealtMul",
    ArtsDealtMul => "artsDealtMul",
    ArtsAttackAddition => "artsAttackAddition",
    DmgTakenMul => "dmgTakenMul",
    PhysTakenMul => "physTakenMul",
    ElementalTakenMul => "elementalTakenMul",
    ArtsTakenMul => "artsTakenMul",
    TrueTakenMul => "trueTakenMul",
    HealingDealtMul => "healingDealtMul",
    HealingTakenMul => "healingTakenMul",
    AtkScaleMul => "atkScaleMul",
    RedeployMul => "redeployMul",
    CostMul => "costMul",
    ElemTakenMul => "elemTakenMul",
);
ids!(Flag, FLAG_KEYS,
    Stun => "stun",
    Freeze => "freeze",
    Cold => "cold",
    Silence => "silence",
    Disarm => "disarm",
    Stealth => "stealth",
    StealthOff => "stealthOff",
    Reveal => "reveal",
    Camou => "camou",
    Bind => "bind",
    Sleep => "sleep",
    Levitate => "levitate",
    Groundbind => "groundbind",
    Float => "float",
    BlockFly => "blockFly",
    NoNewBlock => "noNewBlock",
    Liftoff => "liftoff",
    NoMove => "noMove",
    NoBlock => "noBlock",
    NoSp => "noSp",
    NoHeal => "noHeal",
    HealFree => "healFree",
    Isolated => "isolated",
    Untargetable => "untargetable",
    Invulnerable => "invulnerable",
    Unblockable => "unblockable",
    Fear => "fear",
    Attract => "attract",
    Tremble => "tremble",
    Unbalanced => "unbalanced",
    Taunt => "taunt",
    HitCount => "hitCount",
    HitCountArts => "hitCountArts",
    BurstLock => "burstLock",
    NoDisplace => "noDisplace",
    SelfBound => "selfBound",
    // No sleep takes hold while the buff lasts.
    SleepImmune => "sleepImmune",
    DeployOverlap => "deployOverlap",
    // Hold HP at one and run fatal-hit hooks.
    Undeadable => "undeadable",
    // The hit counter cancels each hit it counts (attack/health.rs apply_hp_decrease).
    HitCancel => "hitCancel",
    BaseAspdFloor => "baseAspdFloor",
);

const _: () = assert!(FLAG_KEYS.len() <= u64::BITS as usize);

pub(super) const fn flag_mask<const N: usize>(flags: [Flag; N]) -> u64 {
    let (mut mask, mut i) = (0, 0);
    while i < N {
        mask |= 1 << flags[i] as u8;
        i += 1;
    }
    mask
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(super) struct Attributes {
    pub flags: u64,
    /// The later of ground binding and levitation determines movement.
    pub bound_last: bool,
    /// The `key_bit` of every buff held: a clear bit means no buff of such a key.
    pub keys: u64,
    pub permanent_range: f64,
    pub slow_down: f64,
    pub has_palsy: bool,
    pub timed: bool,
    // Lifecycle code can remove effects before installing their replacement.
    pub buff_count: u32,
    // Only the order, keys and timer classes affect the per-frame plan.
    pub buff_work: Option<super::BuffWork>,
    // One accumulator per key. Each modifier is exclusively additive or multiplicative.
    values: [f64; MOD_KEYS.len()],
}
impl Default for Attributes {
    fn default() -> Self {
        // One bit of `flags` per flag.
        const { assert!(FLAG_KEYS.len() <= u64::BITS as usize) };
        Self {
            values: NEUTRAL,
            flags: 0,
            bound_last: false,
            keys: 0,
            permanent_range: 0.,
            slow_down: 1.,
            has_palsy: false,
            timed: false,
            buff_count: 0,
            buff_work: None,
        }
    }
}
/// One of 64 bits for a buff key, from its length and its last eight bytes.
#[inline]
pub(super) fn key_bit(key: &str) -> u64 {
    let bytes = key.as_bytes();
    let tail = match bytes.last_chunk() {
        Some(tail) => u64::from_le_bytes(*tail),
        None => bytes.iter().fold(0, |tail, &b| tail << 8 | u64::from(b)),
    };
    let mixed = (tail ^ bytes.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    1 << (mixed >> 58)
}
// Only installed buffs use this cache. Hooks may edit a detached descriptor
// before put(), so decode on installation, never when a descriptor is built.
// Scalar and two-stat effects fit inline. Larger tables retain their original order.
#[derive(Clone, Debug, Default)]
pub(super) struct Compiled {
    ids: [Option<Attr>; 2],
    values: [f64; 2],
    pub flags: u64,
    extra: Option<Box<ExtraStats>>,
    pub injury_mod: bool,
    pub legacy_shield: bool,
}

#[derive(Clone, Debug, Default)]
struct ExtraStats {
    values: Vec<(Attr, f64)>,
    buff_damage: f64,
}

impl Attr {
    fn affects_injury(self) -> bool {
        matches!(
            self,
            Attr::DmgTakenMul
                | Attr::PhysTakenMul
                | Attr::ArtsTakenMul
                | Attr::ElementalTakenMul
                | Attr::TrueTakenMul
                | Attr::DodgePhys
                | Attr::DodgeArts
        )
    }
}

impl Compiled {
    pub fn stat(buff: &Buff, id: Attr) -> Option<f64> {
        let c = &buff.compiled;
        if !c.injury_mod {
            return None;
        }
        if c.ids[0] == Some(id) {
            Some(c.values[0])
        } else if c.ids[1] == Some(id) {
            Some(c.values[1])
        } else {
            c.extra.as_ref()?.values.iter().find(|(key, _)| *key == id).map(|&(_, x)| x)
        }
    }

    pub fn buff_damage(&self) -> f64 {
        self.extra.as_ref().map_or(0., |x| x.buff_damage)
    }

    pub fn numeric<const N: usize>(stats: [(Attr, f64); N]) -> Self {
        const {
            assert!(N == 1 || N == 2);
        }
        let mut out = Self::default();
        for (i, (attr, x)) in stats.into_iter().enumerate() {
            assert!(x.is_finite() && !out.ids.contains(&Some(attr)));
            out.ids[i] = Some(attr);
            out.values[i] = x;
            out.injury_mod |= attr.affects_injury();
        }
        out
    }

    /// Whether these are exactly the modifiers held.
    pub fn is<const N: usize>(&self, stats: [(Attr, f64); N]) -> bool {
        self.extra.is_none()
            && (0..2).all(|k| match stats.get(k) {
                Some(&(attr, x)) => self.ids[k] == Some(attr) && self.values[k] == x,
                None => self.ids[k].is_none(),
            })
    }

    pub fn as_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (id, x) in self.ids.iter().zip(self.values) {
            if let Some(id) = id {
                map.insert(MOD_KEYS[*id as usize].into(), x.into());
            }
        }
        serde_json::Value::Object(map)
    }

    pub fn read(buff: &Buff, fault: &mut Option<String>) -> Self {
        // A cloned descriptor may have different flags or a replaced dynamic map.
        let mut out = if buff.mods.get().is_some() {
            Self::default()
        } else {
            buff.compiled.clone()
        };
        out.flags = 0;
        let mut count = 0;
        if let Some(mods) = buff.mods.get().and_then(serde_json::Value::as_object) {
            for (key, value) in mods {
                let Some(id) = Attr::decode(key) else {
                    match key.as_str() {
                        "shield" => out.legacy_shield = true,
                        "buffDamageMul" => {
                            out.extra.get_or_insert_default().buff_damage = value.as_f64().unwrap_or(0.);
                        }
                        k if fault.is_none() && !super::BUFF_LOCAL_MODS.contains(&k) => {
                            *fault = Some(format!("modifier {key}"));
                        }
                        _ => {}
                    }
                    continue;
                };
                out.injury_mod |= id.affects_injury();
                if let Some(x) = value.as_f64() {
                    if count < out.ids.len() {
                        out.ids[count] = Some(id);
                        out.values[count] = x;
                        count += 1;
                    } else {
                        out.extra.get_or_insert_default().values.push((id, x));
                    }
                }
            }
        }
        if let Some(flags) = buff.flags.as_object() {
            for (key, value) in flags {
                match Flag::decode(key) {
                    Some(id) if value == true => out.flags |= 1 << id as u8,
                    None if fault.is_none() => *fault = Some(format!("flag {key}")),
                    _ => {}
                }
            }
        }
        out
    }
}

const MULTIPLIER: [bool; MOD_KEYS.len()] = {
    let mut entries = [false; MOD_KEYS.len()];
    let mut j = 0;
    while j < entries.len() {
        entries[j] = matches!(MOD_KEYS[j].as_bytes(), [.., b'M', b'u', b'l']);
        j += 1;
    }
    entries
};
const NEUTRAL: [f64; MOD_KEYS.len()] = {
    let mut values = [-0.; MOD_KEYS.len()];
    let mut i = 0;
    while i < values.len() {
        if MULTIPLIER[i] {
            values[i] = 1.;
        }
        i += 1;
    }
    values
};

impl Attributes {
    #[inline]
    pub fn sum(&self, id: Attr) -> f64 {
        if MULTIPLIER[id as usize] {
            -0.
        } else {
            self.values[id as usize]
        }
    }

    #[inline]
    pub fn product(&self, id: Attr) -> f64 {
        if MULTIPLIER[id as usize] {
            self.values[id as usize]
        } else {
            1.
        }
    }

    #[inline]
    fn apply(&mut self, buff: &Buff, id: Attr, x: f64) {
        let i = id as usize;
        if MULTIPLIER[i] {
            self.values[i] *= crate::math::powi(x, buff.stacks as i32);
        } else {
            self.values[i] += x * buff.stacks as f64;
        }
        if matches!(id, Attr::RangeExtend) && buff.persist && !buff.left.is_finite() {
            self.permanent_range += x * buff.stacks as f64;
        }
    }

    /// Compare exactly the inputs used below. Larger modifier maps must be reapplied
    /// in their original order, even when the first two slots agree.
    pub fn same_contribution(old: &Buff, new: &Buff) -> bool {
        let (a, b) = (&old.compiled, &new.compiled);
        a.extra.is_none()
            && b.extra.is_none()
            && a.ids == b.ids
            && a.values.map(f64::to_bits) == b.values.map(f64::to_bits)
            && a.flags == b.flags
            && old.stacks == new.stacks
            && old.persist == new.persist
            && old.left.is_finite() == new.left.is_finite()
            && old.ticker.is_some() == new.ticker.is_some()
            && old.enemy_bleed.is_some() == new.enemy_bleed.is_some()
            && old.key == new.key
            && old.value.map(f64::to_bits) == new.value.map(f64::to_bits)
    }

    pub fn rebuild(&mut self, buffs: &[Buff]) {
        let (before, bound_last) = (self.flags, self.bound_last);
        *self = Self::default();
        self.buff_count = u32::try_from(buffs.len()).unwrap_or(0);
        for buff in buffs {
            let c = &buff.compiled;
            self.flags |= c.flags;
            self.keys |= key_bit(&buff.key);
            self.has_palsy |= buff.key == "palsy";
            if buff.key == "slowdown"
                && let Some(slow) = buff.value
            {
                self.slow_down = self.slow_down.min(1. - slow);
            }
            self.timed |= buff.left.is_finite() || buff.ticker.is_some() || buff.enemy_bleed.is_some();
            for (id, x) in c.ids.into_iter().zip(c.values) {
                if let Some(id) = id {
                    self.apply(buff, id, x);
                }
            }
            if let Some(extra) = &c.extra {
                for &(id, x) in &extra.values {
                    self.apply(buff, id, x);
                }
            }
        }
        let on = |flags: u64, flag: Flag| flags & 1 << flag as u8 != 0;
        let (bound, lifted) = (Flag::Groundbind, Flag::Levitate);
        self.bound_last = on(self.flags, bound)
            && (!on(self.flags, lifted)
                || if on(before, bound) == on(before, lifted) { bound_last } else { on(before, lifted) });
    }
}
