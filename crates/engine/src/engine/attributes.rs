use super::Buff;
// Decode the public names once when a buff changes. Reads during stepping use numeric slots.
macro_rules! ids {
    ($name:ident, $table:ident, $($id:ident => $key:literal),+,) => {
        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub enum $name { $($id),+ }
        pub(super) const $table: &[&str] = &[$($key),+];
        impl $name {
            fn decode(key:&str)->Option<Self>{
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
    Undying => "undying",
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
    DeployOverlap => "deployOverlap",
    // Non-forced HP loss leaves an undying unit with at least 1 HP.
    Undeadable => "undeadable",
    // The hit counter cancels each hit it counts (attack/health.rs apply_hp_decrease).
    HitCancel => "hitCancel",
);

#[derive(Clone, Debug)]
pub(super) struct Attributes {
    pub sum: [f64; MOD_KEYS.len()],
    pub product: [f64; MOD_KEYS.len()],
    pub flags: u64,
    pub permanent_range: f64,
}
impl Default for Attributes {
    fn default() -> Self {
        Self {
            sum: [-0.; MOD_KEYS.len()],
            product: [1.; MOD_KEYS.len()],
            flags: 0,
            permanent_range: 0.,
        }
    }
}
impl Attributes {
    pub fn rebuild(buffs: &[Buff]) -> Self {
        let mut out = Self::default();
        for buff in buffs {
            if let Some(mods) = buff.mods.as_object() {
                for (key, value) in mods {
                    let (Some(id), Some(x)) = (Attr::decode(key), value.as_f64()) else {
                        continue;
                    };
                    let i = id as usize;
                    if key.ends_with("Mul") {
                        out.product[i] *= crate::math::powi(x, buff.stacks as i32);
                    } else {
                        out.sum[i] += x * buff.stacks as f64;
                    }
                    if matches!(id, Attr::RangeExtend) && buff.persist && !buff.left.is_finite() {
                        out.permanent_range += x * buff.stacks as f64;
                    }
                }
            }
            if let Some(flags) = buff.flags.as_object() {
                for (key, value) in flags {
                    if let Some(id) = Flag::decode(key) {
                        if value == true {
                            out.flags |= 1 << id as u8;
                        }
                    }
                }
            }
        }
        out
    }
}
