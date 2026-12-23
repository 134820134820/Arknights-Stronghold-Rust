// The spawn actions of each wave that show a route preview. Indices count spawn actions only.
pub fn preview_actions(wave: &str) -> &'static [u64] {
    match wave {
        "act3autochess_01" => &[0],
        "act3autochess_03" => &[0, 2],
        "act3autochess_04" => &[0, 3],
        "act3autochess_05" => &[0, 4, 6, 10],
        "act3autochess_06" => &[0, 4, 6, 11],
        "act3autochess_07" => &[0, 5, 7, 13],
        "act3autochess_escaped_multi" => &[0, 1, 2, 3, 4, 5, 7],
        "act3autochess_h01" => &[7, 14],
        "act3autochess_h02" => &[0, 5, 9, 15],
        "act3autochess_h03" => &[0, 6, 9, 11],
        "act3autochess_h04" => &[0, 8, 14, 19],
        "act3autochess_h05" => &[0, 11, 14, 21],
        "act3autochess_h06" => &[0, 11, 13, 22],
        _ => &[],
    }
}
