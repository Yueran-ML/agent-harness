//! Sound by models (video spec §15): the plans that the mixer reads, the stems of media, their
//! processing, the Dialogue Leveler and Matcher, and the Audio Assistant and Music Editor. A
//! parent of the modules of later work packages, which holds their `pub mod` lines and the
//! re-exports of the plan only (the plan itself lives in `plan.rs`).

pub mod dialogue;
pub mod mixing;
pub mod plan;
pub mod process;
pub mod stems;

#[allow(
    unused_imports,
    reason = "what the mixer and the export call, from wave 2 on (V2-12, V2-09)"
)]
pub use plan::{ensure_for_export, plan, Plan, Process};
