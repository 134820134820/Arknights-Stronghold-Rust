// Cargo build helper shared by the content crates. A .reg file names its table,
// execution order, and Rust macro arguments; its stem names the adjacent module.
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::Path,
};

pub fn collect(directory: &str, output: &str, tables: &[(&str, &str)]) {
    let modules = Path::new(directory).canonicalize().unwrap();
    let registry = modules.join("registry");
    println!("cargo::rerun-if-changed={}", registry.display());

    let mut registrations = Vec::new();
    for file in fs::read_dir(&registry).unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("reg") {
            continue;
        }
        let module = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let spec = fs::read_to_string(&path).unwrap();
        registrations.push((module, spec));
    }
    let source = render(&modules, tables, registrations);
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join(output),
        source,
    )
    .unwrap();
}

fn render(modules: &Path, tables: &[(&str, &str)], registrations: Vec<(String, String)>) -> String {
    let mut groups: BTreeMap<_, BTreeMap<_, _>> = tables
        .iter()
        .map(|(name, _)| (*name, BTreeMap::new()))
        .collect();
    let mut seen = BTreeSet::new();
    for (module, spec) in registrations {
        let path = modules.join("registry").join(format!("{module}.reg"));
        let fail = || {
            panic!(
                "expected TABLE INTEGER \"key\" [arguments] in {}",
                path.display()
            )
        };
        let spec = spec.trim();
        let (table, rest) = spec.split_once(char::is_whitespace).unwrap_or_else(fail);
        let (order, args) = rest
            .trim_start()
            .split_once(char::is_whitespace)
            .unwrap_or_else(|| panic!("missing order or key in {}", path.display()));
        let order: i32 = order
            .parse()
            .unwrap_or_else(|_| panic!("invalid order in {}", path.display()));
        let args = args.trim();
        // Only the leading key and optional alias array are lookup keys.
        // Arguments after them can include quoted metadata for typed handlers.
        let quoted_keys = args.strip_prefix('"').and_then(|s| s.split_once('"'));
        let (key, tail) =
            quoted_keys.unwrap_or_else(|| panic!("invalid key in {}", path.display()));
        let aliases = tail.trim_start().strip_prefix('[').map(|s| {
            s.split_once(']')
                .unwrap_or_else(|| panic!("unclosed aliases in {}", path.display()))
                .0
        });
        for key in std::iter::once(key).chain(
            aliases
                .into_iter()
                .flat_map(|s| s.split(',').map(|a| a.trim().trim_matches('"'))),
        ) {
            assert!(
                seen.insert((table.to_owned(), key.to_owned())),
                "duplicate key {table}:{key} in {}",
                path.display()
            );
        }
        groups
            .get_mut(table)
            .unwrap_or_else(|| panic!("unknown table {table} in {}", path.display()))
            .insert((order, module), args.to_owned());
    }

    let mut source = String::new();
    for &(name, header) in tables {
        let entries = &groups[name];
        for (_, module) in entries.keys() {
            let file = modules.join(format!("{module}.rs"));
            writeln!(source, "#[path = {file:?}] mod {module};").unwrap();
        }
        writeln!(source, "{header}").unwrap();
        for ((_, module), args) in entries {
            writeln!(source, "    {module} => {args};").unwrap();
        }
        writeln!(source, "}}").unwrap();
    }
    source
}

#[cfg(test)]
mod tests {
    use super::render;
    use std::path::Path;

    fn fragment(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn registration_order_survives_an_opposite_merge_order() {
        let mut registrations = vec![
            fragment("omega", "kits 500 \"o\""),
            fragment("alpha", "kits 500 \"a\""),
            fragment("zeta", "kits 100 \"z\" : install"),
        ];
        let root = Path::new("src");
        let tables = &[("kits", "register_kits! {")];
        let original = render(root, tables, registrations.clone());
        registrations.reverse();
        assert_eq!(original, render(root, tables, registrations));
        let rows: Vec<_> = original.lines().filter(|s| s.contains(" => ")).collect();
        assert_eq!(
            rows,
            [
                "    zeta => \"z\" : install;",
                "    alpha => \"a\";",
                "    omega => \"o\";"
            ]
        );
    }

    #[test]
    #[should_panic(expected = "duplicate key lookup:shared")]
    fn rejects_duplicate_keys_including_aliases() {
        let regs = vec![
            fragment("first", r#"lookup 50 "other" ["shared"]"#),
            fragment("second", r#"lookup 10 "shared""#),
        ];
        render(
            Path::new("src"),
            &[("lookup", "register_handlers! {")],
            regs,
        );
    }
}
