//! Large projects on disk, for the benchmarks: a project of
//! [`columbina_model::samples::large`] written as the engine writes one, so that an engine
//! opens it as it opens any project.
//!
//! The media of such a project is not there: its paths lead nowhere. Opening the project reads
//! no file of media, so the engine opens it all the same; the store and the model never open
//! one either. What does open the files finds none: an engine that makes proxies fails each
//! that it tries (start it `--headless` or with `--no-proxies`, and it tries none), and a frame,
//! a thumbnail or a waveform of such media is refused when it is asked for. So what is measured
//! of such a project is the project: opening it, changing it, saving it and saying what a
//! frame shows, not reading pictures or sound.

use std::path::PathBuf;

use columbina_model::samples::large::{large, Spec};
use columbina_model::Project;

use crate::store::{Store, StoreError};

/// Write the large project of `spec` and `seed` as the project of `dir`, which is made if it is
/// not there, in place of any that it holds; and give the store and the project. The file is
/// what [`Store::save`] writes, the same bytes for the same spec and seed.
///
/// # Errors
/// The directory cannot be made, what it holds cannot be opened, or the project cannot be
/// written.
///
/// # Panics
/// As [`large`]: the spec asks for what cannot be made.
pub fn write_large(
    dir: impl Into<PathBuf>,
    spec: &Spec,
    seed: u64,
) -> Result<(Store, Project), StoreError> {
    let (store, _) = Store::open(dir)?;
    let project = large(spec, seed);
    store.save(&project)?;
    Ok((store, project))
}
