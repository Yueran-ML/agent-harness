//! The fake plugin of the tests of the engine: that of the tests of `columbina-media`
//! (`media/fake-plugin/fake.rs`), built here too, so that the tests of this crate have it
//! beside the engine (`CARGO_BIN_EXE_columbina-fake-plugin`).

#[path = "../../media/fake-plugin/fake.rs"]
mod fake;

fn main() {
    fake::run();
}
