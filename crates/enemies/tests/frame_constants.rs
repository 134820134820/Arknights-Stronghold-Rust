// Clip lengths and event times are whole frames at 30 fps. Written as three-decimal seconds (1.567 for
// 47 frames) they land past the frame, and a cast's ceil(seconds / DT) takes one frame more, so they
// are written as frames over 30. This test flags any literal within 0.03 frame of a whole frame but
// not on it.

fn scan(dir: &std::path::Path, bad: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, bad);
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap();
            let bytes = code.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                let start = i;
                if bytes[i].is_ascii_digit()
                    && (i == 0
                        || !(bytes[i - 1].is_ascii_alphanumeric()
                            || bytes[i - 1] == b'.'
                            || bytes[i - 1] == b'_'))
                {
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                        i += 1;
                    }
                    let lit = &code[start..i];
                    let decimals = lit.split_once('.').map_or(0, |(_, d)| d.len());
                    if decimals == 3
                        && let Ok(x) = lit.parse::<f64>()
                    {
                        let k = x * 30.;
                        let off = (k - k.round()).abs();
                        if off > 1e-6 && off < 0.03 && x < 20. {
                            bad.push(format!(
                                "{}:{}: {lit} (~{} / 30)",
                                path.display(),
                                n + 1,
                                k.round()
                            ));
                        }
                    }
                } else {
                    i += 1;
                }
            }
        }
    }
}

#[test]
fn enemy_animation_times_are_whole_frames() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut bad = Vec::new();
    scan(&root.join("src"), &mut bad);
    // data fallbacks, not animation times
    bad.retain(|b| !b.contains("unbalanced_bleed.rs"));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
