// Faction membership includes nation, group, team and secondary affiliations. A combat bond alone does not
// confer it. The list supplements the nation in the unit data for the affiliations these talents check.
use simcore_engine::engine::Actor;

const EXTRA_TAGS: &[(&str, &str)] = &[
    ("char_1036_fang2", "kazimierz"),  // 历阵锐枪芬, nation rhodes
    ("char_1049_catap2", "kazimierz"), // 雷狼龙S空爆, nation rhodes
    ("char_123_fang", "kazimierz"),    // 芬, nation rhodes
    ("char_148_nearl", "kazimierz"),   // 临光, nation null
    ("char_158_milu", "kazimierz"),    // 守林人, nation rhodes
    ("char_282_catap", "kazimierz"),   // 空爆, nation rhodes
    ("char_4098_vvana", "kazimierz"),  // 薇薇安娜, nation leithanien
    ("char_4116_blkkgt", "kazimierz"), // 锏, nation kjerag
    ("char_210_stward", "kjerag"),     // 史都华德, nation rhodes
    ("char_4114_harold", "kjerag"),    // 哈洛德, nation victoria
    ("char_103_angel", "laterano"),    // 能天使, nation lungmen
    ("char_1041_angel2", "laterano"),  // 新约能天使, nation lungmen
    ("char_211_adnach", "laterano"),   // 安德切尔, nation rhodes
    ("char_4187_graceb", "laterano"),  // 聆音, nation bolivar
    ("char_4217_makoto", "laterano"),  // 结城理, nation null
    ("char_4218_aigis", "laterano"),   // 埃癸斯, nation null
    ("char_4219_yukari", "laterano"),  // 岳羽由加莉, nation null
    ("char_4220_kormr", "laterano"),   // 虎狼丸, nation null
    ("char_1022_flwr2", "minos"),      // 撷英调香师, nation rhodes
    ("char_181_flower", "minos"),      // 调香师, nation rhodes
    ("char_4056_titi", "minos"),       // 缇缇, nation sargon
    ("char_1014_nearl2", "rhodes"),    // 耀骑士临光, nation kazimierz
    ("char_1035_wisdel", "rhodes"),    // 维什戴尔, nation null
    ("char_1050_chen3", "rhodes"),     // 赤刃明霄陈, nation yan
    ("char_113_cqbw", "rhodes"),       // W, nation null
    ("char_128_plosis", "rhodes"),     // 白面鸮, nation columbia
    ("char_148_nearl", "rhodes"),      // 临光, nation null
    ("char_230_savage", "rhodes"),     // 暴行, nation rim
    ("char_4016_kazema", "rhodes"),    // 风丸, nation higashi
    ("char_1015_aglna2", "siracusa"),  // 予愿安洁莉娜, nation rhodes
    ("char_102_texas", "siracusa"),    // 德克萨斯, nation lungmen
    ("char_1028_texas2", "siracusa"),  // 缄默德克萨斯, nation lungmen
    ("char_144_red", "siracusa"),      // 红, nation rhodes
    ("char_1502_crosly", "siracusa"),  // 弑君者, nation rhodes
    ("char_298_susuro", "siracusa"),   // 苏苏洛, nation rhodes
];

pub(super) fn has_group_tag(a: &Actor, tag: &str) -> bool {
    in_group(a.character_id().unwrap_or(""), a.nation(), tag)
}

pub(super) fn in_group(id: &str, nation: Option<&str>, tag: &str) -> bool {
    nation == Some(tag) || EXTRA_TAGS.iter().any(|&(extra, group)| group == tag && extra == id)
}
