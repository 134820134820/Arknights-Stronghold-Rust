#[path = "../../build/registry.rs"]
mod registry;

fn main() {
    registry::collect(
        "src",
        "abilities.rs",
        &[("abilities", "register_abilities! {")],
    );
}
