// Faction membership includes nation, group, team and secondary affiliations. A combat bond alone does not
// confer it. The list supplements the nation in the unit data for the affiliations these talents check.
use simcore_engine::engine::Actor;

const EXTRA_TAGS: &[(&str, &str)] = &[
    ("char_1036_fang2", "kazimierz"),  // 历阵锐枪芬, nation rhodes
    ("char_4098_vvana", "kazimierz"),  // 薇薇安娜, nation leithanien
    ("char_4116_blkkgt", "kazimierz"), // 锏, nation kjerag
    ("char_4114_harold", "kjerag"),    // 哈洛德, nation victoria
    ("char_103_angel", "laterano"),    // 能天使, nation lungmen
    ("char_1041_angel2", "laterano"),  // 新约能天使, nation lungmen
    ("char_4056_titi", "minos"),       // 缇缇, nation sargon
    ("char_1014_nearl2", "rhodes"),    // 耀骑士临光, nation kazimierz
    ("char_1035_wisdel", "rhodes"),    // 维什戴尔, nation null
    ("char_1050_chen3", "rhodes"),     // 赤刃明霄陈, nation yan
    ("char_113_cqbw", "rhodes"),       // W, nation null
    ("char_4016_kazema", "rhodes"),    // 风丸, nation higashi
    ("char_1026_gvial2", "sargon"),    // 百炼嘉维尔, nation rhodes
    ("char_4055_bgsnow", "sargon"),    // 鸿雪, nation rhodes
    ("char_4204_mantra", "sargon"),    // 真言, nation rhodes
    ("char_4222_taraxa", "sargon"),    // 风絮, nation yan
    ("char_426_billro", "sargon"),     // 卡涅利安, nation leithanien
    ("char_1015_aglna2", "siracusa"),  // 予愿安洁莉娜, nation rhodes
    ("char_1028_texas2", "siracusa"),  // 缄默德克萨斯, nation lungmen
    ("char_1502_crosly", "siracusa"),  // 弑君者, nation rhodes
];

pub(super) fn has_group_tag(a: &Actor, tag: &str) -> bool {
    in_group(a.character_id().unwrap_or(""), a.nation(), tag)
}

pub(super) fn in_group(id: &str, nation: Option<&str>, tag: &str) -> bool {
    nation == Some(tag) || EXTRA_TAGS.iter().any(|&(extra, group)| group == tag && extra == id)
}
