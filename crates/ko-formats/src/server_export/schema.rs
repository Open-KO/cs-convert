//! Stored column names and types from 51k, 51p, 51q and SVD-103.
use super::Cell;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Storage {
    Uint8,
    Int8,
    Int16,
    Int32,
    Float64,
    Text,
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: std::borrow::Cow<'static, str>,
    pub storage: Storage,
    pub default: Option<&'static str>,
}

impl Column {
    pub(super) fn parse(&self, value: &str) -> Option<Cell> {
        use Storage::*;
        Some(match self.storage {
            Uint8 => Cell::Integer(value.parse::<u8>().ok()?.into()),
            Int8 => Cell::Integer(value.parse::<i8>().ok()?.into()),
            Int16 => Cell::Integer(value.parse::<i16>().ok()?.into()),
            Int32 => Cell::Integer(value.parse().ok()?),
            Float64 => {
                let value: f64 = value.parse().ok()?;
                if !value.is_finite() {
                    return None;
                }
                Cell::Real(value)
            }
            Text if value.len() <= 4096 => Cell::Text(value.into()),
            Text => return None,
        })
    }
}

pub(super) struct Schema {
    pub name: &'static str,
    pub required: bool,
    pub key: &'static [&'static str],
    pub columns: &'static [Column],
}

macro_rules! columns {
    ($($name:ident: $storage:ident $(= $default:literal)?),* $(,)?) => {
        &[$(Column {
            name: std::borrow::Cow::Borrowed(stringify!($name)),
            storage: Storage::$storage,
            default: columns!(@default $($default)?),
        }),*]
    };
    (@default $default:literal) => { Some($default) };
    (@default) => { None };
}

// The NPC export stores the drop key later than the monster export.
macro_rules! template_columns {
    (($($monster_drop:tt)*), ($($npc_drop:tt)*)) => {
        columns![
            sSid: Int16,
            strName: Text = "",
            sPid: Int16,
            sSize: Int16,
            iWeapon1: Int32 = "0",
            iWeapon2: Int32 = "0",
            byGroup: Uint8,
            byActType: Uint8,
            byType: Uint8,
            byFamily: Uint8,
            byRank: Uint8 = "0",
            byTitle: Uint8 = "0",
            iSellingGroup: Int32 = "0",
            sLevel: Int16,
            iExp: Int32,
            iLoyalty: Int32 = "0",
            iHpPoint: Int32,
            sMpPoint: Int16 = "0",
            sAtk: Int16 = "0",
            sAc: Int16,
            sHitRate: Int16,
            sEvadeRate: Int16,
            sDamage: Int16,
            sAttackDelay: Int16,
            bySpeed1: Uint8,
            bySpeed2: Uint8,
            sStandtime: Int16,
            $($monster_drop)*
            iMagic1: Int32 = "0",
            iMagic2: Int32 = "0",
            iMagic3: Int32 = "0",
            sFireR: Int16,
            sColdR: Int16,
            sLightningR: Int16,
            sMagicR: Int16 = "0",
            sDiseaseR: Int16 = "0",
            sPoisonR: Int16,
            sLightR: Int16 = "0",
            sBulk: Int16,
            byAttackRange: Uint8,
            bySearchRange: Uint8,
            byTracingRange: Uint8,
            iMoney: Int32 = "0",
            $($npc_drop)*
            byDirectAttack: Uint8,
            byMagicAttack: Uint8 = "0",
            byMoneyType: Uint8 = "0",
        ]
    };
}
const K_MONSTER: &[Column] = template_columns!((sItem: Int16 = "0",), ());
const K_NPC: &[Column] = template_columns!((), (sItem: Int16 = "0",));
const K_NPCPOS: &[Column] = columns![
    ZoneID: Uint8,
    NpcID: Int16,
    ActType: Uint8,
    RegenType: Uint8,
    DungeonFamily: Uint8,
    SpecialType: Uint8 = "0",
    TrapNumber: Uint8 = "0",
    LeftX: Int32,
    TopZ: Int32,
    RightX: Int32,
    BottomZ: Int32,
    LimitMinZ: Int32,
    LimitMinX: Int32,
    LimitMaxX: Int32,
    LimitMaxZ: Int32,
    NumNPC: Uint8,
    RegTime: Int16,
    byDirection: Uint8 = "0",
    DotCnt: Uint8,
    path: Text,
    // MAP-900 (Q-2652): the event room the copies belong to; values above 250 are reported by the conversion.
    Room: Int16 = "0",
];
const ZONE_INFO: &[Column] = columns![
    ServerNo: Int32 = "0",
    ZoneNo: Int32,
    strZoneName: Text,
    InitX: Int32,
    InitZ: Int32,
    InitY: Int32 = "0",
    Type: Uint8 = "0",
    RoomEvent: Uint8 = "0",
    bz: Text = "",
];
// Gate columns are accepted as unread CSV columns (SVD-103).
/// SVD-103 (MAP-560, Q-2192): the NPC talk trigger rows, read only when the conversion asks for them.
const EVENT_TRIGGER: &[Column] = columns![
    nIndex: Int32,
    bNpcType: Uint8,
    sNpcID: Int16,
    nTriggerNum: Int32,
];

/// SVD-103 (Q-2192): `EVENT_TRIGGER` is read only from a source without `Quest_Helper` (MAP-560); otherwise it is one
/// of SVD-104's accepted tables, left unread.
pub(super) const EVENT_TRIGGER_TABLE: &str = "EVENT_TRIGGER";

/// Whether the schema table `name` is left out of this read: `EVENT_TRIGGER` unless `event_trigger` (Q-2192).
pub(super) fn left_out(name: &str, event_trigger: bool) -> bool {
    name == EVENT_TRIGGER_TABLE && !event_trigger
}

const START_POSITION: &[Column] = columns![
    ZoneID: Uint8,
    sKarusX: Int16,
    sKarusZ: Int16,
    sElmoradX: Int16,
    sElmoradZ: Int16,
    bRangeX: Uint8,
    bRangeZ: Uint8,
];
const HOME: &[Column] = columns![
    Nation: Uint8,
    ElmoZoneX: Int32,
    ElmoZoneZ: Int32,
    ElmoZoneLX: Uint8,
    ElmoZoneLZ: Uint8,
    KarusZoneX: Int32,
    KarusZoneZ: Int32,
    KarusZoneLX: Uint8,
    KarusZoneLZ: Uint8,
    FreeZoneX: Int32,
    FreeZoneZ: Int32,
    FreeZoneLX: Uint8,
    FreeZoneLZ: Uint8,
    BattleZoneX: Int32,
    BattleZoneZ: Int32,
    BattleZoneLX: Uint8,
    BattleZoneLZ: Uint8,
    BattleZone2X: Int32 = "0",
    BattleZone2Z: Int32 = "0",
    BattleZone2LX: Uint8 = "0",
    BattleZone2LZ: Uint8 = "0",
];
const EVENT: &[Column] = columns![
    ZoneNum: Uint8,
    EventNum: Int16,
    Type: Uint8,
    Cond1: Text = "0",
    Cond2: Text = "0",
    Cond3: Text = "0",
    Cond4: Text = "0",
    Cond5: Text = "0",
    Exec1: Text,
    Exec2: Text,
    Exec3: Text,
    Exec4: Text = "0",
    Exec5: Text = "0",
];
const LEVEL_UP: &[Column] = columns![
    level: Uint8,
    Exp: Int32,
];
const COEFFICIENT: &[Column] = columns![
    sClass: Int16,
    ShortSword: Float64,
    Sword: Float64,
    Axe: Float64,
    Club: Float64,
    Spear: Float64,
    Pole: Float64 = "0",
    Staff: Float64,
    Bow: Float64,
    Hp: Float64,
    Mp: Float64,
    Sp: Float64,
    Ac: Float64,
    Hitrate: Float64,
    Evasionrate: Float64,
];
const ITEM: &[Column] = columns![
    Num: Int32,
    strName: Text = "",
    Kind: Uint8,
    Slot: Uint8,
    Race: Uint8 = "0",
    Class: Uint8 = "0",
    Damage: Int16,
    Delay: Int16,
    Range: Int16,
    Weight: Int16 = "0",
    Duration: Int16,
    BuyPrice: Int32 = "0",
    SellPrice: Int32 = "0",
    Ac: Int16,
    Countable: Uint8 = "0",
    Effect1: Int32 = "0",
    Effect2: Int32 = "0",
    ReqLevel: Uint8 = "0",
    ReqLevelMax: Uint8 = "0",
    ReqRank: Uint8 = "0",
    ReqTitle: Uint8 = "0",
    ReqStr: Uint8 = "0",
    ReqSta: Uint8 = "0",
    ReqDex: Uint8 = "0",
    ReqIntel: Uint8 = "0",
    ReqCha: Uint8 = "0",
    SellingGroup: Uint8 = "0",
    ItemType: Uint8 = "0",
    Hitrate: Int16,
    Evasionrate: Int16,
    DaggerAc: Int16 = "0",
    SwordAc: Int16 = "0",
    MaceAc: Int16 = "0",
    AxeAc: Int16 = "0",
    SpearAc: Int16 = "0",
    BowAc: Int16 = "0",
    FireDamage: Uint8,
    IceDamage: Uint8,
    LightningDamage: Uint8,
    PoisonDamage: Uint8,
    HPDrain: Uint8,
    MPDamage: Uint8,
    MPDrain: Uint8,
    MirrorDamage: Uint8,
    Droprate: Uint8 = "0",
    StrB: Int16,
    StaB: Int16,
    DexB: Int16,
    IntelB: Int16,
    ChaB: Int16 = "0",
    MaxHpB: Int16,
    MaxMpB: Int16,
    FireR: Int16 = "0",
    ColdR: Int16 = "0",
    LightningR: Int16 = "0",
    MagicR: Int16 = "0",
    PoisonR: Int16 = "0",
    CurseR: Int16 = "0",
];
const K_MONSTER_ITEM: &[Column] = columns![
    sIndex: Int16,
    iItem01: Int32,
    sPersent01: Int16,
    iItem02: Int32,
    sPersent02: Int16,
    iItem03: Int32,
    sPersent03: Int16,
    iItem04: Int32,
    sPersent04: Int16,
    iItem05: Int32,
    sPersent05: Int16,
];
const ITEM_UPGRADE: &[Column] = columns![
    nIndex: Int32,
    nOriginType: Int32,
    nOriginItem: Int32,
    nReqItem1: Int32,
    nReqItem2: Int32,
    nReqItem3: Int32,
    nReqItem4: Int32,
    nReqItem5: Int32,
    nReqItem6: Int32,
    nReqItem7: Int32,
    nReqItem8: Int32,
    nReqNoah: Int32,
    nGenRate: Int32,
    nGiveItem: Int32,
];
const MAKE_ITEM_GRADECODE: &[Column] = columns![
    byItemIndex: Uint8,
    byGrade_1: Int16,
    byGrade_2: Int16,
    byGrade_3: Int16,
    byGrade_4: Int16,
    byGrade_5: Int16,
    byGrade_6: Int16,
    byGrade_7: Int16,
    byGrade_8: Int16,
    byGrade_9: Int16,
];
const MAKE_WEAPON: &[Column] = columns![
    byLevel: Uint8,
    sClass_1: Int16,
    sClass_2: Int16,
    sClass_3: Int16,
    sClass_4: Int16,
    sClass_5: Int16,
    sClass_6: Int16,
    sClass_7: Int16,
    sClass_8: Int16,
    sClass_9: Int16,
    sClass_10: Int16,
    sClass_11: Int16,
    sClass_12: Int16,
];
const MAKE_DEFENSIVE: &[Column] = columns![
    byLevel: Uint8,
    sClass_1: Int16,
    sClass_2: Int16,
    sClass_3: Int16,
    sClass_4: Int16,
    sClass_5: Int16,
    sClass_6: Int16,
    sClass_7: Int16,
];
// Q-2091: the 1.298-era drop groups (51p §4.3), 30 item numbers each.
const MAKE_ITEM_GROUP: &[Column] = columns![
    iItemGroupNum: Int32,
    iItem_1: Int32,
    iItem_2: Int32,
    iItem_3: Int32,
    iItem_4: Int32,
    iItem_5: Int32,
    iItem_6: Int32,
    iItem_7: Int32,
    iItem_8: Int32,
    iItem_9: Int32,
    iItem_10: Int32,
    iItem_11: Int32,
    iItem_12: Int32,
    iItem_13: Int32,
    iItem_14: Int32,
    iItem_15: Int32,
    iItem_16: Int32,
    iItem_17: Int32,
    iItem_18: Int32,
    iItem_19: Int32,
    iItem_20: Int32,
    iItem_21: Int32,
    iItem_22: Int32,
    iItem_23: Int32,
    iItem_24: Int32,
    iItem_25: Int32,
    iItem_26: Int32,
    iItem_27: Int32,
    iItem_28: Int32,
    iItem_29: Int32,
    iItem_30: Int32,
];
const MAKE_ITEM_LARECODE: &[Column] = columns![
    byLevelGrade: Uint8,
    // SVD-103 leaves sUpgradeItem unread.
    sLareItem: Int16,
    sMagicItem: Int16,
    sGereralItem: Int16,
];
// Q-1997: the skills tables' `Description` columns are not read (SVD-103), so a private server's structure there
// fails nothing (Q-1995).
const MAGIC: &[Column] = columns![
    MagicNum: Int32,
    EnName: Text = "",
    KrName: Text = "",
    BeforeAction: Int32 = "0",
    TargetAction: Int32 = "0",
    SelfEffect: Int32 = "0",
    FlyingEffect: Int32 = "0",
    TargetEffect: Int32 = "0",
    Moral: Int32,
    SkillLevel: Int32,
    Skill: Int32,
    Msp: Int32,
    HP: Int32,
    ItemGroup: Int32 = "0",
    UseItem: Int32,
    CastTime: Int32 = "0",
    ReCastTime: Int32 = "0",
    SuccessRate: Int32 = "0",
    Type1: Int32,
    Type2: Int32,
    Range: Int32 = "0",
    Etc: Int32 = "0",
];
const MAGIC_TYPE1: &[Column] = columns![
    iNum: Int32,
    Name: Text = "",
    Type: Int32,
    HitRate: Int32,
    Hit: Int32,
    AddDamage: Int32,
    Delay: Int32 = "0",
    ComboType: Int32 = "0",
    ComboCount: Int32 = "0",
    ComboDamage: Int32 = "0",
    Range: Int32 = "0",
];
const MAGIC_TYPE2: &[Column] = columns![
    iNum: Int32,
    Name: Text = "",
    HitType: Int32,
    HitRate: Int32,
    AddDamage: Int32,
    AddRange: Int32,
    NeedArrow: Int32,
];
const MAGIC_TYPE3: &[Column] = columns![
    iNum: Int32,
    Radius: Int32,
    Angle: Int32 = "0",
    DirectType: Int32,
    FirstDamage: Int32,
    EndDamage: Int32 = "0",
    TimeDamage: Int32,
    Duration: Int32,
    Attribute: Int32,
];
const MAGIC_TYPE4: &[Column] = columns![
    iNum: Int32,
    BuffType: Int32,
    Radius: Int32,
    Duration: Int32,
    AttackSpeed: Int32 = "0",
    Speed: Int32,
    AC: Int32,
    Attack: Int32,
    MaxHP: Int32,
    HitRate: Int32,
    AvoidRate: Int32,
    Str: Int32,
    Sta: Int32,
    Dex: Int32,
    Intel: Int32,
    Cha: Int32,
    FireR: Int32,
    ColdR: Int32,
    LightningR: Int32,
    MagicR: Int32,
    DiseaseR: Int32,
    PoisonR: Int32,
];
const MAGIC_TYPE5: &[Column] = columns![
    iNum: Int32,
    Name: Text = "",
    Type: Int32,
    ExpRecover: Int32,
    NeedStone: Int32,
];
const MAGIC_TYPE8: &[Column] = columns![
    iNum: Int32,
    Name: Text = "",
    Target: Int32 = "0",
    Radius: Int32,
    WarpType: Int32,
    ExpRecover: Int32,
];
// SVD-103 reads the key and level bounds from the challenge schedule.
const COUPON_SERIAL_LIST: &[Column] = columns![strSerialNum: Text];

// MAP-552's exchange events (Q-2074).
const ITEM_EXCHANGE: &[Column] = columns![
    nIndex: Int32,
    bRandomFlag: Uint8,
    nOriginItemNum1: Int32,
    nOriginItemCount1: Int32,
    nOriginItemNum2: Int32,
    nOriginItemCount2: Int32,
    nOriginItemNum3: Int32,
    nOriginItemCount3: Int32,
    nOriginItemNum4: Int32,
    nOriginItemCount4: Int32,
    nOriginItemNum5: Int32,
    nOriginItemCount5: Int32,
    nExchangeItemNum1: Int32,
    nExchangeItemCount1: Int32,
    nExchangeItemNum2: Int32,
    nExchangeItemCount2: Int32,
    nExchangeItemNum3: Int32,
    nExchangeItemCount3: Int32,
    nExchangeItemNum4: Int32,
    nExchangeItemCount4: Int32,
    nExchangeItemNum5: Int32,
    nExchangeItemCount5: Int32,
];

const MONSTER_CHALLENGE: &[Column] = columns![
    sIndex: Int16,
    bLevelMin: Uint8,
    bLevelMax: Uint8,
];
// SVD-103 leaves bStageLevel unread.
/// 54 (MAP-909): the server's helper rows, for the Lua quest scripts.
const QUEST_HELPER: &[Column] = columns![
    nIndex: Int32,
    bLevel: Uint8 = "0",
    nExp: Int32 = "0",
    bClass: Uint8,
    bNation: Uint8,
    sNpcId: Int16,
    sEventDataIndex: Int16,
    bEventStatus: Uint8,
    nEventTriggerIndex: Int32,
    nExchangeIndex: Int32 = "0",
    nEventTalkIndex: Int32 = "0",
    strLuaFilename: Text,
];

const MONSTER_CHALLENGE_SUMMON_LIST: &[Column] = columns![
    sIndex: Int16,
    bLevel: Uint8,
    bStage: Uint8,
    sTime: Int16,
    sSid: Int16,
    sCount: Int16,
    sPosX: Int16,
    sPosZ: Int16,
    bRange: Uint8,
];

const MAGIC_CLIENT_FALLBACKS: &[(&str, &str)] = &[
    (
        "MAGIC",
        "Skill_Magic_Main_us: MagicNum=1, FlyingEffect=12, Moral=15, SkillLevel=16, Skill=17, Msp=18, HP=19, UseItem=21, CastTime=22, ReCastTime=23, Type1=27, Type2=28, Range=29",
    ),
    (
        "MAGIC_TYPE1",
        "Skill_Magic_1: iNum=1, Type=2, HitRate=3, Hit=4; AddDamage has no client column",
    ),
    (
        "MAGIC_TYPE2",
        "Skill_Magic_2: iNum=1, HitRate=3, AddDamage=4, AddRange=5, NeedArrow=6; column 2 carries projectile flight mode, with no separate client hit-mode column",
    ),
    (
        "MAGIC_TYPE3",
        "Skill_Magic_3: iNum=1, Radius=2, DirectType=3, FirstDamage=4, TimeDamage=5, Duration=6, Attribute=7",
    ),
    (
        "MAGIC_TYPE4",
        "Skill_Magic_4: iNum=1, BuffType=2, Radius=3, Duration=4, AttackSpeed=5, Speed=6, AC=7, Attack=9, MaxHP=11, Str=15, Sta=16, Dex=17, Intel=18, Cha=19, FireR=20, ColdR=21, LightningR=22, MagicR=23, DiseaseR=24, PoisonR=25; HitRate and AvoidRate have no client columns",
    ),
    (
        "MAGIC_TYPE5",
        "no client detail table for Type, ExpRecover or NeedStone",
    ),
    (
        "MAGIC_TYPE8",
        "no client detail table for Radius, WarpType or ExpRecover",
    ),
];

pub(super) fn optional_table_absence(name: &str) -> String {
    let mut reason = String::from("optional table absent");
    if let Some((_, fallback)) = MAGIC_CLIENT_FALLBACKS.iter().find(|(table, _)| *table == name) {
        reason.push_str(&format!(
            ". MAP-480 / MAP-481 client fallback columns (1-based): {fallback}"
        ));
    }
    reason
}

pub(super) static TABLES: &[Schema] = &[
    Schema {
        name: "K_MONSTER",
        required: true,
        key: &["sSid"],
        columns: K_MONSTER,
    },
    Schema {
        name: "K_NPC",
        required: true,
        key: &["sSid"],
        columns: K_NPC,
    },
    Schema {
        name: "K_NPCPOS",
        required: true,
        key: &[],
        columns: K_NPCPOS,
    },
    Schema {
        name: "ZONE_INFO",
        required: true,
        key: &["ZoneNo"],
        columns: ZONE_INFO,
    },
    Schema {
        name: EVENT_TRIGGER_TABLE,
        required: false,
        key: &["nIndex"],
        columns: EVENT_TRIGGER,
    },
    Schema {
        name: "START_POSITION",
        required: false,
        key: &["ZoneID"],
        columns: START_POSITION,
    },
    Schema {
        name: "HOME",
        required: true,
        key: &["Nation"],
        columns: HOME,
    },
    Schema {
        name: "EVENT",
        required: true,
        key: &["ZoneNum", "EventNum"],
        columns: EVENT,
    },
    Schema {
        name: "LEVEL_UP",
        required: true,
        key: &["level"],
        columns: LEVEL_UP,
    },
    Schema {
        name: "COEFFICIENT",
        required: true,
        key: &["sClass"],
        columns: COEFFICIENT,
    },
    Schema {
        name: "ITEM",
        required: true,
        key: &["Num"],
        columns: ITEM,
    },
    Schema {
        name: "K_MONSTER_ITEM",
        required: false,
        key: &["sIndex"],
        columns: K_MONSTER_ITEM,
    },
    Schema {
        name: "ITEM_UPGRADE",
        required: false,
        key: &["nIndex"],
        columns: ITEM_UPGRADE,
    },
    Schema {
        name: "MAKE_ITEM_GRADECODE",
        required: false,
        key: &["byItemIndex"],
        columns: MAKE_ITEM_GRADECODE,
    },
    Schema {
        name: "MAKE_WEAPON",
        required: false,
        key: &["byLevel"],
        columns: MAKE_WEAPON,
    },
    Schema {
        name: "MAKE_DEFENSIVE",
        required: false,
        key: &["byLevel"],
        columns: MAKE_DEFENSIVE,
    },
    Schema {
        name: "MAKE_ITEM_LARECODE",
        required: false,
        key: &["byLevelGrade"],
        columns: MAKE_ITEM_LARECODE,
    },
    Schema {
        name: "MAKE_ITEM_GROUP",
        required: false,
        key: &["iItemGroupNum"],
        columns: MAKE_ITEM_GROUP,
    },
    Schema {
        name: "MAGIC",
        required: false,
        key: &["MagicNum"],
        columns: MAGIC,
    },
    Schema {
        name: "MAGIC_TYPE1",
        required: false,
        key: &["iNum"],
        columns: MAGIC_TYPE1,
    },
    Schema {
        name: "MAGIC_TYPE2",
        required: false,
        key: &["iNum"],
        columns: MAGIC_TYPE2,
    },
    Schema {
        name: "MAGIC_TYPE3",
        required: false,
        key: &["iNum"],
        columns: MAGIC_TYPE3,
    },
    Schema {
        name: "MAGIC_TYPE4",
        required: false,
        key: &["iNum"],
        columns: MAGIC_TYPE4,
    },
    Schema {
        name: "MAGIC_TYPE5",
        required: false,
        key: &["iNum"],
        columns: MAGIC_TYPE5,
    },
    Schema {
        name: "MAGIC_TYPE8",
        required: false,
        key: &["iNum"],
        columns: MAGIC_TYPE8,
    },
    Schema {
        name: "COUPON_SERIAL_LIST",
        required: false,
        key: &[],
        columns: COUPON_SERIAL_LIST,
    },
    Schema {
        name: "ITEM_EXCHANGE",
        required: false,
        key: &["nIndex"],
        columns: ITEM_EXCHANGE,
    },
    Schema {
        name: "QUEST_HELPER",
        required: false,
        key: &["nIndex"],
        columns: QUEST_HELPER,
    },
    Schema {
        name: "MONSTER_CHALLENGE",
        required: false,
        key: &["sIndex"],
        columns: MONSTER_CHALLENGE,
    },
    Schema {
        name: "MONSTER_CHALLENGE_SUMMON_LIST",
        required: false,
        key: &["sIndex"],
        columns: MONSTER_CHALLENGE_SUMMON_LIST,
    },
];
