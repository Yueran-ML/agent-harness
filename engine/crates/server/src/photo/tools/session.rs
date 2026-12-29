//! The tool session of photos (spec §7.1, §7.2): `photo.tool`, `photo.tool.set` and
//! `photo.tool.action`, of the desktop only (as `window.bind` is).
//!
//! Binding a tool takes the pointer of the timeline monitor as `window.bind` takes it
//! (`Viewer::prepare_pointer`, the cursor none for the tools that draw a ring, a cross for the
//! selection tools, a move cursor for the move and free transform tools), hands the photo
//! monitor the tool (`ToolOrder::Bind`, with a [`ToolSink`] made here) and puts a tap on the
//! pointer's sink, which gives the monitor every pointer of the view, and whose loss (the sink
//! replaced by another `view.pointer` or a `window.bind`, stopped, or forgotten as the view or the
//! connection goes) unbinds the tool, reason `pointer`. A connection binds one tool at a time:
//! binding again ends the one before (its tap taken off first, so that its loss does not end the
//! new one). The tool is unbound by `tool: null`, as its connection ends ([`left`]), and by the
//! monitor as another photo is shown (`ended`, reason `photo`).
//!
//! Bindings are numbered by the engine, and kept with the connection that bound them, their
//! photo and their kind. The sink tells the binder `photo.tool.state` in the order it is told,
//! runs the commits of a binding one after another, each on a blocking task (`commit::run`),
//! and asks the jobs that a tool starts for the binder's connection.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot};

use super::{Action, Commit, Paint, ToolRefusal, ToolSink, ToolSpec, KINDS};
use crate::photo::jobs::EngineParts;
use crate::photo::monitor::ToolOrder;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply, State};
use crate::view::{Monitor, Tap};

/// What one engine has bound.
#[derive(Debug, Default)]
pub struct Bindings {
    /// The number of the last binding made.
    last: u64,
    bound: BTreeMap<u64, Bound>,
    /// The connections whose pointer the session took for a tool and has not let go: kept after
    /// the monitor ends a binding (the pointer is still taken, its cursor hidden), until `tool:
    /// null`, another binding, or the pointer's loss.
    pointers: BTreeSet<u64>,
}

/// A tool bound: by which connection, to which photo, of which kind.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "its photo and kind are kept for what reads the registry"
)]
pub struct Bound {
    pub connection: u64,
    pub photo: String,
    pub kind: String,
}

impl Bindings {
    /// The number of a new binding.
    pub fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// `binding` bound as `bound` says.
    pub fn insert(&mut self, binding: u64, bound: Bound) {
        self.bound.insert(binding, bound);
    }

    /// `binding` unbound: what it was, where it was bound.
    pub fn remove(&mut self, binding: u64) -> Option<Bound> {
        self.bound.remove(&binding)
    }

    /// What `binding` is.
    #[must_use]
    pub fn get(&self, binding: u64) -> Option<&Bound> {
        self.bound.get(&binding)
    }

    /// Every binding of `connection` unbound: their numbers.
    pub fn leave(&mut self, connection: u64) -> Vec<u64> {
        let gone: Vec<u64> = self
            .bound
            .iter()
            .filter(|(_, bound)| bound.connection == connection)
            .map(|(binding, _)| *binding)
            .collect();
        for binding in &gone {
            self.bound.remove(binding);
        }
        gone
    }

    /// The pointer taken for a tool of `connection`.
    pub fn took(&mut self, connection: u64) {
        self.pointers.insert(connection);
    }

    /// The pointer of `connection` no longer the session's: whether it was.
    pub fn let_go(&mut self, connection: u64) -> bool {
        self.pointers.remove(&connection)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bindings of each engine, by where its state is, with the state they are of (so that an
/// engine made where one was dropped starts with none).
type Registries = HashMap<usize, (Weak<tokio::sync::Mutex<State>>, Arc<Mutex<Bindings>>)>;

static REGISTRIES: OnceLock<Mutex<Registries>> = OnceLock::new();

/// The bindings of `engine`.
fn registry(engine: &Engine) -> Arc<Mutex<Bindings>> {
    let key = Arc::as_ptr(&engine.state) as usize;
    let mut all = lock(REGISTRIES.get_or_init(Mutex::default));
    if let Some((state, bindings)) = all.get(&key) {
        if state
            .upgrade()
            .is_some_and(|state| Arc::ptr_eq(&state, &engine.state))
        {
            return Arc::clone(bindings);
        }
    }
    let made = Arc::new(Mutex::new(Bindings::default()));
    all.insert(key, (Arc::downgrade(&engine.state), Arc::clone(&made)));
    made
}

/// Whether `method` is one of the tool session's.
#[must_use]
pub fn is_method(method: &str) -> bool {
    matches!(
        method,
        "photo.tool" | "photo.tool.set" | "photo.tool.action"
    )
}

/// `photo.tool`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    photo: String,
    #[serde(default)]
    tool: Option<AskedTool>,
    #[serde(default)]
    revision: Option<u64>,
}

/// The tool that `photo.tool` asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskedTool {
    kind: String,
    #[serde(default)]
    layer: Option<String>,
    #[serde(default)]
    target: Option<Painting>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    options: Option<Value>,
}

/// What a tool paints, as it is asked.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Painting {
    Pixels,
    Mask,
}

/// `photo.tool.set`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetOptions {
    binding: u64,
    options: Value,
}

/// `photo.tool.action`.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Acted {
    binding: u64,
    action: ActionName,
}

/// An action, as it is asked.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ActionName {
    Cancel,
    Commit,
    ClearSource,
    Reset,
}

impl From<ActionName> for Action {
    fn from(name: ActionName) -> Action {
        match name {
            ActionName::Cancel => Action::Cancel,
            ActionName::Commit => Action::Commit,
            ActionName::ClearSource => Action::ClearSource,
            ActionName::Reset => Action::Reset,
        }
    }
}

/// A refusal of the tool session: `-32001`, with `data.reason`.
fn refused(reason: &str, message: impl Into<String>) -> Fault {
    Fault::new(rpc::REFUSED, message).with_data(json!({"reason": reason}))
}

/// The fault that tells a tool's refusal.
fn fault_of(refusal: &ToolRefusal) -> Fault {
    refused(refusal.reason, refusal.message.clone())
}

/// The refusal of a client that is not the desktop, or of an engine that draws in no window.
fn desktop_only() -> Fault {
    refused(
        "desktop",
        "only the desktop binds a tool of photos, to the view of an engine that draws in a window",
    )
}

/// The refusal of a binding that is not the connection's.
fn not_bound(binding: u64) -> Fault {
    refused(
        "binding",
        format!("no tool of this connection is bound as {binding}"),
    )
}

/// The refusal of what the photo monitor did not answer.
fn stopped() -> Fault {
    refused("failed", "the photo monitor has stopped")
}

/// The spec of the tool that `asked` asks for.
fn spec_of(asked: AskedTool) -> Result<ToolSpec, Fault> {
    if !KINDS.contains(&asked.kind.as_str()) {
        return Err(Fault::params(format!(
            "there is no tool {} on photos, but {}",
            asked.kind,
            KINDS.join(", ")
        ))
        .with_data(json!({"reason": "kind"})));
    }
    Ok(ToolSpec {
        kind: asked.kind,
        layer: asked.layer,
        paint: if matches!(asked.target, Some(Painting::Mask)) {
            Paint::Mask
        } else {
            Paint::Pixels
        },
        name: asked.name,
        options: asked.options.unwrap_or_else(|| json!({})),
    })
}

/// The name of the cursor that a tool of `kind` shows as `view.pointer` writes it.
fn cursor_name(kind: &str) -> &'static str {
    match super::cursor_of(kind) {
        clavilux_view::Cursor::None => "none",
        clavilux_view::Cursor::Move => "move",
        _ => "crosshair",
    }
}

/// Answer `photo.tool`, `photo.tool.set` and `photo.tool.action` of a client of `kind` on
/// `connection`.
///
/// # Errors
/// The client is not the desktop, or the engine is headless (`-32001`, `desktop`); the params
/// are not what the method takes (`-32602`); the binding is not the connection's (`binding`);
/// the photo is not the one shown (`photo`), or the project is not at the revision given
/// (`stale`); the tool refuses (its reason); or the answer cannot be queued.
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if kind != Kind::Desktop {
        return Err(desktop_only().into());
    }
    let result = match method {
        "photo.tool" => {
            let asked: Asked = rpc::params(
                method,
                r#"{"photo": "p1", "tool": {"kind": "brush", "layer": "y1", "target"?: "pixels" | "mask", "name"?, "options"?} | null, "revision"?}"#,
                params,
            )?;
            if let Some(tool) = asked.tool {
                bind(engine, connection, kind, asked.photo, tool, asked.revision).await?
            } else {
                unbind(engine, connection, kind).await?
            }
        }
        "photo.tool.set" => {
            let asked: SetOptions =
                rpc::params(method, r#"{"binding": 1, "options": {"size": 40}}"#, params)?;
            set_options(engine, connection, asked).await?
        }
        "photo.tool.action" => {
            let asked: Acted = rpc::params(
                method,
                r#"{"binding": 1, "action": "cancel" | "commit" | "clear_source" | "reset"}"#,
                params,
            )?;
            act(engine, connection, asked).await?
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(closed) => Reply::Refused(closed),
    })
}

/// Bind `asked` to the pointer of the timeline monitor for `connection` (see the module).
#[allow(
    clippy::too_many_lines,
    reason = "the checks, the tool before, the pointer, the monitor and the tap, in their order"
)]
async fn bind(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    photo: String,
    asked: AskedTool,
    revision: Option<u64>,
) -> Result<Value, Fault> {
    let monitor = engine
        .transport()
        .photo_monitor()
        .ok_or_else(desktop_only)?;
    let spec = spec_of(asked)?;
    if monitor.showing().as_deref() != Some(photo.as_str()) {
        return Err(refused(
            "photo",
            format!("the timeline monitor does not show photo {photo}: show it first"),
        ));
    }
    if let Some(revision) = revision {
        let now = engine.state.lock().await.revision();
        if now != revision {
            return Err(refused(
                "stale",
                format!("the project is at revision {now}, not {revision}"),
            ));
        }
    }
    let bindings = registry(engine);
    // The tool that this connection bound before ends first, its tap taken off, so that taking
    // the pointer again does not end the new one by the old one's loss.
    engine.viewer().tap(Monitor::Timeline, connection.id, None);
    let before = lock(&bindings).leave(connection.id);
    for binding in before {
        let _ = monitor.tool(ToolOrder::Unbind {
            binding: Some(binding),
            reason: "binding",
        });
    }
    take_pointer(engine, connection, kind, cursor_name(&spec.kind)).await?;
    let binding = {
        let mut bindings = lock(&bindings);
        bindings.took(connection.id);
        bindings.number()
    };
    let parts = engine.parts();
    let sink = Sink::start(
        Arc::clone(&parts),
        Teller {
            connection: connection.id,
            photo: photo.clone(),
            kind: spec.kind.clone(),
        },
        monitor.clone(),
        Arc::clone(&bindings),
    );
    let (reply, answer) = oneshot::channel();
    let sent = monitor.tool(ToolOrder::Bind {
        binding,
        photo: photo.clone(),
        spec: spec.clone(),
        sink,
        parts,
        reply,
    });
    let made = if sent.is_err() {
        Err(stopped())
    } else {
        answer
            .await
            .map_err(|_| stopped())
            .and_then(|made| made.map_err(|refusal| fault_of(&refusal)))
    };
    if let Err(fault) = made {
        lock(&bindings).let_go(connection.id);
        let _ = release_pointer(engine, connection, kind).await;
        return Err(fault);
    }
    lock(&bindings).insert(
        binding,
        Bound {
            connection: connection.id,
            photo,
            kind: spec.kind.clone(),
        },
    );
    let unbind = unbinding(monitor.clone());
    let tap = Tap {
        pointer: Arc::new(move |instance: u64, pointer: &clavilux_view::Pointer| {
            monitor.pointer(instance, pointer);
        }),
        lost: lost(Arc::clone(&bindings), connection.id, binding, unbind),
    };
    if !engine
        .viewer()
        .tap(Monitor::Timeline, connection.id, Some(tap))
    {
        // The pointer was taken by another as the tool was bound.
        {
            let mut bindings = lock(&bindings);
            bindings.remove(binding);
            bindings.let_go(connection.id);
        }
        if let Some(monitor) = engine.transport().photo_monitor() {
            let _ = monitor.tool(ToolOrder::Unbind {
                binding: Some(binding),
                reason: "pointer",
            });
        }
        return Err(refused(
            "pointer",
            "the pointer of the timeline monitor was taken as the tool was bound",
        ));
    }
    Ok(json!({"binding": binding, "kind": spec.kind}))
}

/// What unbinds a binding at the photo monitor `monitor`, for a reason.
fn unbinding(monitor: crate::photo::Monitor) -> Arc<dyn Fn(u64, &'static str) + Send + Sync> {
    Arc::new(move |binding: u64, reason: &'static str| {
        let _ = monitor.tool(ToolOrder::Unbind {
            binding: Some(binding),
            reason,
        });
    })
}

/// What the tap of `binding`, of `connection`, does as it loses its pointer: the pointer no
/// longer the session's, and the binding unbound, reason `pointer`.
pub(super) fn lost(
    bindings: Arc<Mutex<Bindings>>,
    connection: u64,
    binding: u64,
    unbind: Arc<dyn Fn(u64, &'static str) + Send + Sync>,
) -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(move || {
        let was = {
            let mut bindings = lock(&bindings);
            bindings.let_go(connection);
            bindings.remove(binding)
        };
        if was.is_some() {
            unbind(binding, "pointer");
        }
    })
}

/// The tool of `connection` unbound (`tool: null`), and the pointer let go where the session
/// took it and it is still the connection's.
async fn unbind(engine: &Engine, connection: &Connection, kind: Kind) -> Result<Value, Fault> {
    let Some(monitor) = engine.transport().photo_monitor() else {
        return Ok(json!({"binding": null, "kind": null}));
    };
    let bindings = registry(engine);
    engine.viewer().tap(Monitor::Timeline, connection.id, None);
    let (gone, took) = {
        let mut bindings = lock(&bindings);
        (
            bindings.leave(connection.id),
            bindings.let_go(connection.id),
        )
    };
    for binding in gone {
        let _ = monitor.tool(ToolOrder::Unbind {
            binding: Some(binding),
            reason: "unbound",
        });
    }
    if took {
        release_pointer(engine, connection, kind).await?;
    }
    Ok(json!({"binding": null, "kind": null}))
}

/// The pointer of the timeline monitor taken for `connection`, with the cursor `cursor`, as
/// `window.bind` takes it.
async fn take_pointer(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    cursor: &str,
) -> Result<(), Fault> {
    let pointer = serde_json::value::to_raw_value(
        &json!({"monitor": "timeline", "on": true, "cursor": cursor}),
    )
    .expect("parameters");
    let change = engine
        .viewer()
        .prepare_pointer(kind, connection.id, connection.sender(), Some(&pointer))
        .await?;
    change.apply().await?;
    change.commit();
    Ok(())
}

/// The pointer of the timeline monitor let go, where it is `connection`'s.
async fn release_pointer(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
) -> Result<(), Fault> {
    let pointer = serde_json::value::to_raw_value(&json!({"monitor": "timeline", "on": false}))
        .expect("parameters");
    let change = engine
        .viewer()
        .prepare_pointer(kind, connection.id, connection.sender(), Some(&pointer))
        .await?;
    if change.owned_by(connection.id) {
        change.apply().await?;
        change.commit();
    }
    Ok(())
}

/// The binding `binding`, refused where it is not `connection`'s.
fn own(engine: &Engine, connection: u64, binding: u64) -> Result<(), Fault> {
    let bindings = registry(engine);
    let owned = lock(&bindings)
        .get(binding)
        .is_some_and(|bound| bound.connection == connection);
    if owned {
        Ok(())
    } else {
        Err(not_bound(binding))
    }
}

/// `photo.tool.set`: the options given merged into the bound tool's.
async fn set_options(
    engine: &Engine,
    connection: &Connection,
    asked: SetOptions,
) -> Result<Value, Fault> {
    own(engine, connection.id, asked.binding)?;
    let monitor = engine
        .transport()
        .photo_monitor()
        .ok_or_else(desktop_only)?;
    let (reply, answer) = oneshot::channel();
    monitor
        .tool(ToolOrder::Set {
            binding: asked.binding,
            options: asked.options,
            reply,
        })
        .map_err(|_| stopped())?;
    answer
        .await
        .map_err(|_| stopped())?
        .map_err(|refusal| fault_of(&refusal))?;
    Ok(json!({}))
}

/// `photo.tool.action`: what the bound tool is asked to do; its phase then.
async fn act(engine: &Engine, connection: &Connection, asked: Acted) -> Result<Value, Fault> {
    own(engine, connection.id, asked.binding)?;
    let monitor = engine
        .transport()
        .photo_monitor()
        .ok_or_else(desktop_only)?;
    let (reply, answer) = oneshot::channel();
    monitor
        .tool(ToolOrder::Action {
            binding: asked.binding,
            action: asked.action.into(),
            reply,
        })
        .map_err(|_| stopped())?;
    answer
        .await
        .map_err(|_| stopped())?
        .map_err(|refusal| fault_of(&refusal))
}

/// The connection `connection` ended: its tools unbound (`Engine::leave` calls this after the
/// viewer has forgotten it, which let go of its pointer and its tap).
#[allow(
    clippy::unused_async,
    reason = "Engine::leave awaits it among its other cleanups of a connection"
)]
pub async fn left(engine: &Engine, connection: u64) {
    let gone = {
        let bindings = registry(engine);
        let mut bindings = lock(&bindings);
        bindings.let_go(connection);
        bindings.leave(connection)
    };
    if gone.is_empty() {
        return;
    }
    if let Some(monitor) = engine.transport().photo_monitor() {
        for binding in gone {
            let _ = monitor.tool(ToolOrder::Unbind {
                binding: Some(binding),
                reason: "connection",
            });
        }
    }
}

/// Who `photo.tool.state` is told to, and of what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Teller {
    pub(super) connection: u64,
    pub(super) photo: String,
    pub(super) kind: String,
}

impl Teller {
    /// `value` (an object) of `binding`, with the binding, the photo and the kind.
    pub(super) fn stated(&self, binding: u64, value: Value) -> Value {
        let mut told = if let Value::Object(told) = value {
            told
        } else {
            let mut told = Map::new();
            told.insert("value".into(), value);
            told
        };
        told.insert("binding".into(), json!(binding));
        told.insert("photo".into(), json!(self.photo));
        told.insert("kind".into(), json!(self.kind));
        Value::Object(told)
    }

    /// `photo.tool.state` of `value` told to the binder.
    async fn tell(&self, parts: &EngineParts, value: &Value) {
        parts
            .state
            .lock()
            .await
            .tell_connection(self.connection, "photo.tool.state", value);
    }
}

/// What the sink hands its task, in the order it is told.
enum Work {
    /// A state told.
    /// A stroke's commit.
    Commit { binding: u64, commit: Commit },
    /// A job asked.
    Job {
        binding: u64,
        kind: String,
        params: Value,
        name: Option<String>,
    },
}

/// The sink of a bound tool: what the photo monitor calls back, handed to a task of the
/// engine's runtime, never blocking the monitor.
struct Sink {
    teller: Teller,
    work: mpsc::UnboundedSender<Work>,
    states: mpsc::UnboundedSender<Value>,
    bindings: Arc<Mutex<Bindings>>,
}

impl Sink {
    /// The sink of a binding of `teller`'s, its task started on the engine's runtime.
    fn start(
        parts: Arc<EngineParts>,
        teller: Teller,
        monitor: crate::photo::Monitor,
        bindings: Arc<Mutex<Bindings>>,
    ) -> Arc<dyn ToolSink> {
        let (work, inbox) = mpsc::unbounded_channel();
        let runtime = parts.runtime.clone();
        let (states, mut notifications) = mpsc::unbounded_channel::<Value>();
        let notices = teller.clone();
        let connected = Arc::clone(&parts);
        runtime.spawn(async move {
            while let Some(value) = notifications.recv().await {
                notices.tell(&connected, &value).await;
            }
        });
        runtime.spawn(run(parts, teller.clone(), monitor, inbox, states.clone()));
        Arc::new(Sink {
            teller,
            work,
            states,
            bindings,
        })
    }
}

impl ToolSink for Sink {
    fn state(&self, binding: u64, value: Value) {
        // A binding that the monitor ended (another photo shown) is no longer bound.
        if value.get("phase").and_then(Value::as_str) == Some("ended") {
            lock(&self.bindings).remove(binding);
        }
        let _ = self.states.send(self.teller.stated(binding, value));
    }

    fn commit(&self, binding: u64, commit: Commit, _revision: u64) {
        self.state(binding, json!({"phase": "committing"}));
        let _ = self.work.send(Work::Commit { binding, commit });
    }

    fn job(&self, binding: u64, kind: String, params: Value, name: Option<String>) {
        let _ = self.work.send(Work::Job {
            binding,
            kind,
            params,
            name,
        });
    }
}

/// The task of a sink: what it is handed, one after another, until the sink is dropped.
async fn run(
    parts: Arc<EngineParts>,
    teller: Teller,
    monitor: crate::photo::Monitor,
    mut inbox: mpsc::UnboundedReceiver<Work>,
    states: mpsc::UnboundedSender<Value>,
) {
    while let Some(work) = inbox.recv().await {
        match work {
            Work::Commit { binding, commit } => {
                let blocking = Arc::clone(&parts);
                let connection = teller.connection;
                let landed = tokio::task::spawn_blocking(move || {
                    let sender = blocking.state.blocking_lock().connection_queue(connection);
                    let Some(sender) = sender else {
                        blocking.pixels.unstage(&commit.staged);
                        return Err(ToolRefusal::new("cancelled", "the connection ended"));
                    };
                    let _owner = crate::photo::select::ProbeOwner::for_client(Some(sender));
                    super::commit::run(&blocking, commit)
                })
                .await
                .unwrap_or_else(|_| {
                    Err(ToolRefusal::new(
                        "failed",
                        "the commit of the stroke stopped",
                    ))
                });
                let _ = monitor.tool(ToolOrder::Committed {
                    binding,
                    revision: landed.as_ref().ok().copied(),
                });
                let told = match landed {
                    Ok(revision) => json!({"phase": "done", "revision": revision}),
                    Err(refusal) => json!({
                        "phase": "refused",
                        "reason": refusal.reason,
                        "message": refusal.message,
                    }),
                };
                let _ = states.send(teller.stated(binding, told));
            }
            Work::Job {
                binding,
                kind,
                params,
                name,
            } => {
                let told = match ask_job(&parts, &teller, &kind, params, name) {
                    Ok(job) => json!({"phase": "idle", "job": job}),
                    Err(fault) => json!({
                        "phase": "refused",
                        "reason": fault
                            .data
                            .as_ref()
                            .and_then(|data| data.get("reason"))
                            .cloned()
                            .unwrap_or_else(|| json!("job")),
                        "message": fault.message,
                    }),
                };
                let _ = states.send(teller.stated(binding, told));
            }
        }
    }
}

/// A job of `kind` (with `params`, and `name` for a layer it makes) asked for the binder's
/// connection, as `photo.job` of the desktop would ask it (the queue sets its `kind`): its id.
fn ask_job(
    parts: &EngineParts,
    teller: &Teller,
    kind: &str,
    params: Value,
    name: Option<String>,
) -> Result<String, Fault> {
    let fields = if let Value::Object(fields) = params {
        fields
    } else {
        Map::new()
    };
    parts.jobs.ask(
        Kind::Desktop,
        teller.connection,
        &teller.photo,
        kind,
        Value::Object(fields),
        name,
    )
}
