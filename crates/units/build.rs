#[path = "../../build/registry.rs"]
mod registry;

fn main() {
    registry::collect("src/authored", "kits.rs", &[("kits", "register_kits! {")]);
}
