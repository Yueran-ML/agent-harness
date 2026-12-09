//! The fake plugin of the tests of the engine: that of the tests of `clavilux-media`
//! (`media/fake-plugin/fake.rs`), built here too, so that the tests of this crate have it
//! beside the engine (`CARGO_BIN_EXE_clavilux-fake-plugin`).

#[path = "../../media/fake-plugin/fake.rs"]
mod fake;

fn main() {
    fake::run();
}
