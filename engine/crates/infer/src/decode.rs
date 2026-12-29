//! Decoders run step by step (§8.1 of the video AI spec, D13): the key-value cache of a decoder
//! graph kept by the runtime between its steps, never copied into vectors.
//!
//! - A [`Stepper`] binds its inputs and its outputs by name (`ort::session::IoBinding`): the
//!   presents of the cache are bound to the memory of the graphics card where its session runs
//!   on `DirectML`, to the processor's where it runs there or on `CoreML` (the memory of a Mac
//!   is the card's and the processor's alike, and `CoreML` takes and gives the processor's), kept
//!   as values of ONNX Runtime and bound as the pasts of the next step; the outputs that are not
//!   of the cache are bound to the processor's memory and copied out, in the registry's order.
//! - The first step (and the first after [`Stepper::reset`]) is given every past of length 0;
//!   the entries of the cache that are `fixed` (a cross-attention's) are taken from its presents
//!   and given unchanged after, their presents never read again.
//! - A stepper holds the lock of its session only while it steps, so that two steppers of one
//!   graph (two transcriptions at once) alternate.
//! - The decoding loops of the models take a [`Step`], so that their tests give a fake.
//!
//! Nothing here is called before the runtime's environment is made: a stepper is made of a
//! session (`Runtime::stepper`), which loads the library first.

use std::fmt;
use std::sync::Arc;

use ort::memory::{AllocationDevice, AllocatorType, MemoryInfo, MemoryType};
use ort::session::{IoBinding, RunOptions};
use ort::value::{DynValue, Tensor};

use crate::registry::{CacheSpec, File, TensorSpec};
use crate::runtime::{caught, Device};
use crate::session::{self, Cancel, OrRun as _, SharedSession, Watcher};
use crate::tensor::{Input, Output};
use crate::{lock, InferError};

/// What stands for the number of the layer in the names of an entry of a cache.
pub const LAYER: &str = "{layer}";

/// A decoder run step by step, its cache kept between the steps: what the decoding loops of the
/// models take (`&mut dyn Step`), a [`Stepper`] in the engine and a fake in their tests.
pub trait Step {
    /// One step: `inputs` are the graph's inputs that are not of the cache, in the registry's
    /// order; the cache of the step before is given as the pasts; the outputs that are not of
    /// the cache come back in the registry's order.
    ///
    /// # Errors
    /// [`InferError::Cancelled`] where `cancel` is set; [`InferError::Run`] where the step fails.
    fn step(&mut self, inputs: Vec<Input>, cancel: &Cancel) -> Result<Vec<Output>, InferError>;
    /// Forget the cache: the next step is a first one.
    fn reset(&mut self);
    /// The length of the cache that grows.
    fn length(&self) -> i64;
}

/// An entry of a cache for one layer: its past and its present with the layer's number put in,
/// its shape (-1 for its length), the dimension its length runs along, and whether it is kept
/// from the first step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layered {
    pub(crate) past: String,
    pub(crate) present: String,
    pub(crate) shape: Vec<i64>,
    pub(crate) axis: usize,
    pub(crate) fixed: bool,
}

/// The entries of `cache` for each of its layers: layer after layer, and within a layer in the
/// order of its entries.
///
/// # Errors
/// [`InferError::Corrupt`] where an entry's axis is not one of its dimensions.
pub(crate) fn expand(cache: &CacheSpec) -> Result<Vec<Layered>, InferError> {
    let mut expanded = Vec::new();
    for layer in 0..cache.layers {
        let number = layer.to_string();
        for entry in &cache.entries {
            let axis = usize::try_from(entry.axis).unwrap_or(usize::MAX);
            if axis >= entry.shape.len() {
                return Err(InferError::Corrupt(format!(
                    "the cache entry {} (its axis {} is not one of its {} dimensions)",
                    entry.past,
                    entry.axis,
                    entry.shape.len()
                )));
            }
            expanded.push(Layered {
                past: entry.past.replace(LAYER, &number),
                present: entry.present.replace(LAYER, &number),
                shape: entry.shape.clone(),
                axis,
                fixed: entry.fixed,
            });
        }
    }
    Ok(expanded)
}

/// The dimensions of the past of `entry` at a first step: its shape, of length 0 along its axis.
///
/// # Errors
/// [`InferError::Corrupt`] where another of its dimensions is not a size.
pub(crate) fn first_shape(entry: &Layered) -> Result<Vec<usize>, InferError> {
    entry
        .shape
        .iter()
        .enumerate()
        .map(|(at, &dimension)| {
            if at == entry.axis {
                Ok(0)
            } else {
                usize::try_from(dimension).map_err(|_| {
                    InferError::Corrupt(format!(
                        "the cache entry {} (its dimension {at} is {dimension})",
                        entry.past
                    ))
                })
            }
        })
        .collect()
}

/// The names that the inputs given to a step are bound to, in the registry's order: the names
/// that the registry declares (`declared`) where the session has each of them among its inputs
/// that are not of the cache (`free`, in the session's order); else those inputs by position, as
/// a run binds them; and those inputs as they are where the registry declares none.
///
/// # Errors
/// [`InferError::Run`] where the registry declares other names and another count of inputs than
/// the session takes besides its cache.
pub(crate) fn bound_names(
    declared: &[TensorSpec],
    free: &[String],
) -> Result<Vec<String>, InferError> {
    if declared.is_empty() {
        return Ok(free.to_vec());
    }
    if declared.iter().all(|spec| free.contains(&spec.name)) {
        return Ok(declared.iter().map(|spec| spec.name.clone()).collect());
    }
    if declared.len() == free.len() {
        return Ok(free.to_vec());
    }
    let names: Vec<&str> = declared.iter().map(|spec| spec.name.as_str()).collect();
    Err(InferError::Run(format!(
        "the graph takes {free:?} besides its cache, and the registry declares {names:?}"
    )))
}

/// The memory of the processor, which the outputs that are not of the cache are copied out of.
fn processor_memory() -> Result<MemoryInfo<'static>, InferError> {
    MemoryInfo::new(
        AllocationDevice::CPU,
        0,
        AllocatorType::Device,
        MemoryType::Default,
    )
    .or_run()
}

/// The memory of the graphics card that `DirectML` runs on (its first device: the adapter that
/// the sessions on the card are made on), which the cache is kept in there.
#[cfg(not(target_os = "macos"))]
fn card_memory() -> Result<MemoryInfo<'static>, InferError> {
    MemoryInfo::new(
        AllocationDevice::DIRECTML,
        0,
        AllocatorType::Device,
        MemoryType::Default,
    )
    .or_run()
}

/// On macOS, the memory of the processor: `CoreML` has no allocator of its own, and takes and
/// gives the processor's memory, which on a Mac is the card's too.
#[cfg(target_os = "macos")]
fn card_memory() -> Result<MemoryInfo<'static>, InferError> {
    processor_memory()
}

/// The past of `entry` at a first step: a tensor of floats of length 0 (every file of this round
/// takes and gives floats of 32 bits, its fp16 files too).
fn zero_length(entry: &Layered) -> Result<DynValue, InferError> {
    let shape = first_shape(entry)?;
    Ok(Tensor::from_array((shape, Vec::<f32>::new()))
        .or_run()?
        .into_dyn())
}

/// The length of the cache that grows: along its axis, of the first entry that is not fixed (0
/// where there is none or nothing is kept).
fn grown(entries: &[Layered], kept: &[Option<DynValue>]) -> i64 {
    entries
        .iter()
        .zip(kept)
        .find(|(entry, _)| !entry.fixed)
        .and_then(|(entry, value)| {
            value
                .as_ref()?
                .dtype()
                .tensor_shape()?
                .get(entry.axis)
                .copied()
        })
        .unwrap_or(0)
}

fn gave_none(name: &str) -> InferError {
    InferError::Run(format!("the step gave no output {name}"))
}

/// A decoder graph run step by step, its key-value cache kept by the runtime between steps: on
/// the card where its session is there (an `IoBinding` whose presents are bound to the card's
/// memory), as values of ONNX Runtime in the processor's memory where it runs there.
pub struct Stepper {
    /// What it steps, as its errors name it: `<model>/<file>`.
    name: String,
    session: SharedSession,
    sessions: Arc<session::Sessions>,
    binding: IoBinding,
    /// Where the presents of the cache are kept: the card's memory where the session is on the
    /// card, else the processor's.
    kept_on: MemoryInfo<'static>,
    /// Where the outputs that are not of the cache are copied out of: the processor's memory.
    copied_on: MemoryInfo<'static>,
    /// The names that the inputs of a step are bound to, in the registry's order.
    inputs: Vec<String>,
    /// The outputs that are not of the cache, in the session's order.
    outputs: Vec<String>,
    /// The outputs as the registry declares them: their order and their types.
    declared: Vec<TensorSpec>,
    entries: Vec<Layered>,
    /// What is kept of each entry: its present of the step before (of the first step where it is
    /// fixed); none before the first step.
    kept: Vec<Option<DynValue>>,
    length: i64,
    stepped: bool,
}

impl fmt::Debug for Stepper {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Stepper")
            .field("name", &self.name)
            .field("length", &self.length)
            .field("stepped", &self.stepped)
            .finish_non_exhaustive()
    }
}

impl Stepper {
    /// A stepper of `session`, the session of `file` made for `device`, whose cache is `cache`:
    /// `name` is what its errors call it.
    ///
    /// # Errors
    /// [`InferError::Corrupt`] where the cache's entries are not well formed; [`InferError::Run`]
    /// where the session has no input or output of the names of an entry, takes other inputs
    /// besides its cache than the registry declares, or cannot be bound.
    pub(crate) fn new(
        name: String,
        session: SharedSession,
        sessions: Arc<session::Sessions>,
        device: Device,
        file: &File,
        cache: &CacheSpec,
    ) -> Result<Stepper, InferError> {
        let entries = expand(cache)?;
        let names = |outlets: &[ort::value::Outlet]| -> Vec<String> {
            outlets
                .iter()
                .map(|outlet| outlet.name().to_owned())
                .collect()
        };
        let (binding, inputs, outputs) = {
            let held = lock(&session);
            let binding = held.create_binding().or_run()?;
            (binding, names(held.inputs()), names(held.outputs()))
        };
        for entry in &entries {
            if !inputs.contains(&entry.past) || !outputs.contains(&entry.present) {
                return Err(InferError::Run(format!(
                    "{name}: the graph has no input {} or no output {} of its cache",
                    entry.past, entry.present
                )));
            }
        }
        let free_inputs: Vec<String> = inputs
            .into_iter()
            .filter(|input| !entries.iter().any(|entry| entry.past == *input))
            .collect();
        let free_outputs: Vec<String> = outputs
            .into_iter()
            .filter(|output| !entries.iter().any(|entry| entry.present == *output))
            .collect();
        let inputs = bound_names(&file.inputs, &free_inputs)?;
        let copied_on = processor_memory()?;
        // Where the card's memory cannot be named, the cache is kept in the processor's: the
        // steps copy it to the card and back, and still run.
        let kept_on = match device {
            Device::Gpu => card_memory().unwrap_or_else(|_| copied_on.clone()),
            Device::Cpu => copied_on.clone(),
        };
        let kept = entries.iter().map(|_| None).collect();
        Ok(Stepper {
            name,
            session,
            sessions,
            binding,
            kept_on,
            copied_on,
            inputs,
            outputs: free_outputs,
            declared: file.outputs.clone(),
            entries,
            kept,
            length: 0,
            stepped: false,
        })
    }

    /// One step: `inputs` are the graph's inputs that are not of the cache, in the registry's
    /// order (the cache's are left out); the cache of the step before is given back as its pasts
    /// (of length 0 at the first step, or after [`Stepper::reset`]); the outputs that are not of
    /// the cache are copied out, in the registry's order.
    ///
    /// # Errors
    /// [`InferError::Cancelled`] where `cancel` is set before or while it runs;
    /// [`InferError::Run`] where it is given another count of inputs than the graph takes
    /// besides its cache, or the run fails or gives no output of a name bound. A step that fails
    /// leaves the cache as it was.
    pub fn step(&mut self, inputs: Vec<Input>, cancel: &Cancel) -> Result<Vec<Output>, InferError> {
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        if inputs.len() != self.inputs.len() {
            return Err(InferError::Run(format!(
                "{}: given {} inputs, of the {} that it takes besides its cache",
                self.name,
                inputs.len(),
                self.inputs.len()
            )));
        }
        let result = caught(|| self.step_held(inputs, cancel), InferError::Run);
        if let Err(error) = &result {
            self.sessions.failed(&self.session, error);
        }
        result
    }

    /// Forget the cache: the next step is a first one. What was kept is let go of.
    pub fn reset(&mut self) {
        self.kept = self.entries.iter().map(|_| None).collect();
        self.binding.clear_inputs();
        self.length = 0;
        self.stepped = false;
    }

    /// The length of the cache that grows (0 before the first step).
    #[must_use]
    pub fn length(&self) -> i64 {
        self.length
    }

    /// The step, its session's lock held while it binds and runs. What is kept changes only once
    /// the run gave every output bound.
    fn step_held(
        &mut self,
        inputs: Vec<Input>,
        cancel: &Cancel,
    ) -> Result<Vec<Output>, InferError> {
        let first = !self.stepped;
        let shared = Arc::clone(&self.session);
        let mut held = lock(&shared);
        self.bind(inputs, first)?;
        let options = Arc::new(RunOptions::new().or_run()?);
        let terminating = Arc::clone(&options);
        let watcher = Watcher::start(cancel.clone(), move || {
            let _ = terminating.terminate();
        });
        let ran = held
            .run_binding_with_options(&self.binding, &options)
            .or_run();
        let terminated = watcher.stop();
        if terminated || cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let mut given = ran?;
        let mut presents = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let present = if first || !entry.fixed {
                let value = given
                    .remove(entry.present.as_str())
                    .ok_or_else(|| gave_none(&entry.present))?;
                Some(value)
            } else {
                None
            };
            presents.push(present);
        }
        let mut copied = Vec::with_capacity(self.outputs.len());
        for name in &self.outputs {
            let value = given.remove(name.as_str()).ok_or_else(|| gave_none(name))?;
            let element = self
                .declared
                .iter()
                .find(|spec| spec.name == *name)
                .map(|spec| spec.element);
            copied.push(session::copy_out(name, &value, element)?);
        }
        drop(given);
        drop(held);
        for (slot, present) in self.kept.iter_mut().zip(presents) {
            if let Some(present) = present {
                *slot = Some(present);
            }
        }
        self.length = grown(&self.entries, &self.kept);
        self.stepped = true;
        let order: Vec<&str> = self
            .declared
            .iter()
            .map(|spec| spec.name.as_str())
            .collect();
        Ok(session::in_order(copied, &order))
    }

    /// Bind what a step takes and gives: `inputs` by the names of the graph's inputs that are
    /// not of the cache, the cache of the step before as the pasts (of length 0 at a first
    /// step), the outputs that are not of the cache to the processor's memory, and the presents
    /// to where the cache is kept (a fixed entry's at a first step only). The outputs are bound
    /// again at every step: a present of another length is a new tensor, never the one bound as
    /// the past.
    fn bind(&mut self, inputs: Vec<Input>, first: bool) -> Result<(), InferError> {
        for (name, input) in self.inputs.iter().zip(inputs) {
            let value = session::tensor_of(input)?;
            self.binding.bind_input(name.as_str(), &value).or_run()?;
        }
        for (entry, kept) in self.entries.iter().zip(&self.kept) {
            if let Some(value) = kept {
                self.binding
                    .bind_input(entry.past.as_str(), value)
                    .or_run()?;
            } else {
                let empty = zero_length(entry)?;
                self.binding
                    .bind_input(entry.past.as_str(), &empty)
                    .or_run()?;
            }
        }
        self.binding.clear_outputs();
        for name in &self.outputs {
            self.binding
                .bind_output_to_device(name.as_str(), &self.copied_on)
                .or_run()?;
        }
        for entry in self.entries.iter().filter(|entry| first || !entry.fixed) {
            self.binding
                .bind_output_to_device(entry.present.as_str(), &self.kept_on)
                .or_run()?;
        }
        Ok(())
    }
}

impl Step for Stepper {
    fn step(&mut self, inputs: Vec<Input>, cancel: &Cancel) -> Result<Vec<Output>, InferError> {
        Stepper::step(self, inputs, cancel)
    }

    fn reset(&mut self) {
        Stepper::reset(self);
    }

    fn length(&self) -> i64 {
        Stepper::length(self)
    }
}
