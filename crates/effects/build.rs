#[path = "../../build/registry.rs"]
mod registry;

fn main() {
    let lookup = (
        "lookup",
        "register_handlers! { lookup, HANDLERS: Handler, install_hooks;",
    );
    for name in ["equipment", "marks", "presets", "synergies", "traits"] {
        let tables = match name {
            "equipment" => vec![
                lookup,
                (
                    "behavior",
                    "register_handlers! { behavior, BEHAVIORS: (&str, Behavior), install_behavior_hooks;",
                ),
            ],
            "traits" => vec![
                lookup,
                (
                    "deferred",
                    "register_handlers! { deferred, DEFERRED: Deferred, install_deferred_hooks;",
                ),
            ],
            "presets" => vec![(
                "lookup",
                "register_handlers! { lookup, HANDLERS: (bool, Handler), install_hooks;",
            )],
            _ => vec![lookup],
        };
        registry::collect(&format!("src/{name}"), &format!("{name}.rs"), &tables);
    }
}
