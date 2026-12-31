//! What the reconciler runtime found in the layout file.
//!
//! A Unit is declared by a `unit()` call and used as a component, so an Item is a
//! node whose `type` is the Unit descriptor rather than a tag name — see ADR 0033.
//! The collecting happens inside the reconciler runtime, where that descriptor is
//! still an object with callable hooks; the render runtime evaluates the same file
//! but its Items go nowhere (ADR 0034).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::sync::RwLock;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::jsx::JsxEvaluator;
// The diff itself — key/value projected Items in, enter/update/exit batches
// out — is QuickJS-independent and shared with a browser Unit's identical
// reconciliation. See `tauler_core::units_reconcile` and ADR 0037.
use tauler_core::units_reconcile::SweepItem;

/// Every Item of one Unit, as the reconciler runtime sees them.
///
/// `unit_index` addresses the live `unit()` object in that runtime's
/// `__tauler_units` array — which is the whole point of collecting there rather
/// than trusting a number from the render runtime. `__estoId` cannot serve: it
/// comes from a process-global counter, so two runtimes in one process number
/// the same Unit differently (ADR 0034).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct UnitBatch {
    /// Index into the reconciler runtime's `__tauler_units`.
    pub unit_index: usize,
    /// Each Item's props, in document order.
    pub items: Vec<Value>,
}

/// Remove every Item from a layout tree.
///
/// An Item draws nothing — a Unit is a statement about the world, not about the
/// bar — and the reconciler finds it in its own evaluation rather than in this
/// tree (ADR 0034). So on the render side it is not merely inert, it is in the
/// way: `build_element` demands a string tag and an Item's `type` is the Unit
/// descriptor, and `layout::first_child` takes a panel's first child as its whole
/// content, so a Unit written above the UI it belongs to would silently swallow
/// that UI.
///
/// Stripping once, here, is what lets a Unit be declared next to the thing it
/// drives instead of hoisted to `<root>` by hand.
pub fn strip_items(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(strip_items).collect()),
        Value::Object(mut map) => {
            if let Some(Value::Array(children)) = map.remove("children") {
                map.insert(
                    "children".to_string(),
                    Value::Array(
                        children
                            .into_iter()
                            .filter(|c| !is_item(c))
                            .map(strip_items)
                            .collect(),
                    ),
                );
            }
            Value::Object(map)
        }
        other => other,
    }
}

/// Whether a node is an Item — an instance of a `unit()`-declared Unit.
fn is_item(node: &Value) -> bool {
    node.get("type")
        .and_then(|t| t.get(optative_script::tags::ESTO_KIND))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// How often a Unit sweeps when the layout file does not say. Short enough that a
/// light switched by hand comes back within a breath, long enough that an idle
/// desktop is not running `observe` in a loop.
pub(crate) const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_secs(5);

/// How often a layout that declares no Units is re-checked.
///
/// The check is a `HashMap` comparison, not an evaluation — so this can be short
/// without costing anything, and a Unit that only appears once some Stream has
/// reported starts reconciling a quarter-second later rather than five seconds
/// later.
const IDLE_POLL: Duration = Duration::from_millis(250);

/// What one Sweep did, and when the next one is due.
///
/// `next_sweep` does not depend on what happened. A Sweep that acted does not
/// earn an earlier next turn: making a Sweep's outcome decide its own cadence is
/// what turned "a hook failed" into "a hook fails a hundred times a second", and
/// the rule that did it has been removed from ADR 0035. One knob — the Unit's
/// `refreshInterval` — sets both how fast it converges and how hard it can hammer
/// when it is broken.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    pub entered: usize,
    pub updated: usize,
    pub exited: usize,
    /// How long until the next Sweep: the shortest `refreshInterval` among the
    /// Units this one swept, since one thread sweeps them together.
    pub next_sweep: Duration,
    /// How many Units the layout declared. Zero means there is nothing to
    /// reconcile and no reason to evaluate again until the data moves.
    pub units: usize,
}

impl SweepReport {
    /// Whether the Sweep changed anything. A log line, not a scheduling input.
    pub fn made_progress(&self) -> bool {
        self.entered + self.updated + self.exited > 0
    }

    fn merge(self, other: SweepReport) -> SweepReport {
        SweepReport {
            entered: self.entered + other.entered,
            updated: self.updated + other.updated,
            exited: self.exited + other.exited,
            next_sweep: self.next_sweep.min(other.next_sweep),
            units: self.units + other.units,
        }
    }
}

/// One turn of reconciliation for every Unit the layout declares: observe, diff,
/// run the hooks the diff calls for.
///
/// The layout is evaluated here, in the reconciler runtime, which is what makes
/// the Items' hooks callable at all (ADR 0034). `stream_values` is the render
/// loop's, so both evaluations see the same data — but they happen at different
/// moments, and only this one decides what gets reconciled.
pub fn sweep(
    evaluator: &JsxEvaluator,
    stream_values: &HashMap<(String, Option<String>), String>,
) -> SweepReport {
    let batches = match evaluator.eval_units(stream_values) {
        Ok(batches) => batches,
        Err(e) => {
            tracing::error!(error = %e, "the reconciler runtime failed to evaluate the layout file");
            return SweepReport::default();
        }
    };
    if batches.is_empty() {
        return SweepReport {
            next_sweep: IDLE_POLL,
            ..SweepReport::default()
        };
    }
    let start = SweepReport {
        next_sweep: Duration::MAX,
        ..SweepReport::default()
    };
    batches
        .iter()
        .fold(start, |acc, batch| acc.merge(sweep_unit(evaluator, batch)))
}

fn sweep_unit(evaluator: &JsxEvaluator, batch: &UnitBatch) -> SweepReport {
    let unit = batch.unit_index;
    let project = |name: &str, item: &Value| evaluator.call_unit_projection(unit, name, item);
    let key_of = |item: &Value| project("key", item).map(|k| json_key(&k));
    let value_of = |item: &Value| project("value", item).unwrap_or(Value::Null);

    // `optativeJsonSet` persists state to a file instead of observing, which is
    // the one thing a Unit in a layout file cannot do (ADR 0035). Left
    // unguarded it looks like a Unit whose world is permanently empty, so every
    // Item enters on every Sweep forever, silently.
    if evaluator.reconciler_kind(unit).as_deref() == Some("optativeJsonSet") {
        tracing::error!(
            "a layout file cannot use optativeJsonSet. A Unit must define `observe`, \
             because tauler reads it to find what the world holds. See ADR 0035"
        );
        return SweepReport {
            next_sweep: refresh_interval(evaluator, unit),
            units: 1,
            ..SweepReport::default()
        };
    }

    // The store is rebuilt from the observation every Sweep rather than carried
    // over, because the observation is the only thing that knows the truth —
    // a hook's return value does not (ADR 0035).
    let observed: Vec<SweepItem> = evaluator
        .observe(unit)
        .and_then(|v| match v {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .filter_map(|(order, item)| {
            Some(SweepItem {
                key: key_of(&item)?,
                value: value_of(&item),
                props: item,
                order,
            })
        })
        .collect();

    let desired: Vec<SweepItem> = batch
        .items
        .iter()
        .enumerate()
        .filter_map(|(order, props)| {
            Some(SweepItem {
                key: key_of(props)?,
                value: value_of(props),
                props: props.clone(),
                order,
            })
        })
        .collect();

    // The diff itself is QuickJS-independent — see `tauler_core::units_reconcile`
    // and ADR 0037, which is also what a browser Unit reconciles through.
    //
    // A batch whose hook the Unit defines neither spelling of runs nothing and
    // counts nothing: a Unit with no `exit` is not managing what it did not
    // declare, and an `observe` that reports the whole world would otherwise hand
    // `exit` every stranger's Item on every Sweep.
    let (exit, update, enter) = tauler_core::units_reconcile::reconcile(desired, observed);
    let exited = evaluator.dispatch_unit_hook(unit, "exit", "exitOne", &exit);
    let updated = evaluator.dispatch_unit_hook(unit, "update", "updateOne", &update);
    let entered = evaluator.dispatch_unit_hook(unit, "enter", "enterOne", &enter);

    SweepReport {
        exited,
        updated,
        entered,
        next_sweep: refresh_interval(evaluator, unit),
        units: 1,
    }
}

/// How often this Unit sweeps, in milliseconds, or the default.
///
/// It sits on the Unit rather than on its reconciler because it is a statement
/// about how fast the world behind the Unit moves, not about which backend reads
/// it. It is also the Unit's blast radius: a Unit that can never converge retries
/// exactly this often, so the same number that buys responsiveness bounds the
/// damage.
fn refresh_interval(evaluator: &JsxEvaluator, unit: usize) -> Duration {
    evaluator
        .unit_property(unit, "refreshInterval")
        .and_then(|v| v.as_u64())
        .map_or(DEFAULT_REFRESH_INTERVAL, Duration::from_millis)
}

/// A key is whatever `key` returned, rendered as JSON so that a string, a number
/// and a tuple all compare the way the layout file meant them to.
fn json_key(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The Stream values a layout file is evaluated against, shared with the render
/// loop so both runtimes read the same data.
pub type SharedStreamValues = Arc<RwLock<HashMap<(String, Option<String>), String>>>;

/// How long a Sweep may run before the watchdog says so, and how often it repeats it.
///
/// A hook is allowed to be slow — `gaming_mode_exit.sh` on this desktop polls for
/// up to forty seconds and that is correct behaviour — so this is not a timeout
/// and nothing is cancelled. It only makes a stuck reconciler visible: without it
/// a hook that never returns stops every Unit for the life of the process and the
/// sole symptom is that nothing converges.
const SWEEP_WATCHDOG_AFTER: Duration = Duration::from_secs(60);

/// The reconciler thread: it owns the second QuickJS runtime and does nothing but
/// Sweep (ADR 0034).
///
/// Nothing here is on the render loop's path. The loop never waits for a Sweep
/// and a Sweep never touches the Dom, so a hook that takes forty seconds shows up
/// as "converged late", not as a dropped frame. Dropping this stops the thread.
pub struct Reconciler {
    /// Never sent on: dropping it is what tells the thread to stop.
    stop: Option<mpsc::Sender<()>>,
    handle: Option<JoinHandle<()>>,
    watchdog: Option<JoinHandle<()>>,
}

impl Reconciler {
    /// Start sweeping `source` on its own thread.
    ///
    /// `stream_values` and `state` (the Stores) are the render loop's,
    /// read fresh each Sweep, so the two runtimes evaluate the same layout against
    /// the same data — as nearly as two evaluations at different moments can.
    pub fn spawn(
        source: String,
        ctx: Value,
        layout_path: Option<PathBuf>,
        stream_values: SharedStreamValues,
        pkg_ctx: Option<crate::pkg::PackageContext>,
        state: crate::jsx::SharedState,
    ) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        // One message when a Sweep starts and one when it ends.
        let (sweeps, sweeps_rx) = mpsc::channel::<()>();
        let watchdog = std::thread::Builder::new()
            .name("tauler-reconciler-watchdog".into())
            .spawn(move || watch_sweeps(&sweeps_rx))
            .expect("spawning the reconciler watchdog");
        let handle = std::thread::Builder::new()
            .name("tauler-reconciler".into())
            .spawn(move || {
                let evaluator = match pkg_ctx {
                    Some(pkg_ctx) => JsxEvaluator::new_reconciler_with_packages(
                        &source,
                        ctx,
                        layout_path.as_deref(),
                        pkg_ctx,
                        state,
                    ),
                    None => {
                        JsxEvaluator::new_reconciler(&source, ctx, layout_path.as_deref(), state)
                    }
                };
                let evaluator = match evaluator {
                    Ok(e) => e,
                    Err(e) => {
                        tracing::error!(error = %e, "the reconciler runtime failed to start");
                        return;
                    }
                };
                let mut swept: Option<(HashMap<_, _>, SweepReport)> = None;
                let mut due = Duration::ZERO;
                while stopped.recv_timeout(due) == Err(RecvTimeoutError::Timeout) {
                    // A layout that declared no Units cannot start declaring one
                    // until its data changes, so re-evaluating it is pure waste,
                    // and the layout being evaluated is the user's, in a runtime
                    // that has a shell.
                    let changed = {
                        let current = stream_values.read().unwrap();
                        let idle =
                            matches!(&swept, Some((last, r)) if r.units == 0 && *last == *current);
                        (!idle).then(|| current.clone())
                    };
                    let Some(values) = changed else {
                        due = IDLE_POLL;
                        continue;
                    };
                    let _ = sweeps.send(());
                    let report = sweep(&evaluator, &values);
                    let _ = sweeps.send(());
                    tracing::debug!(
                        entered = report.entered,
                        updated = report.updated,
                        exited = report.exited,
                        units = report.units,
                        next_sweep_ms = report.next_sweep.as_millis(),
                        "sweep"
                    );
                    due = report.next_sweep;
                    swept = Some((values, report));
                }
            })
            .expect("spawning the reconciler thread");
        Self {
            stop: Some(stop),
            handle: Some(handle),
            watchdog: Some(watchdog),
        }
    }
}

/// Says so, repeatedly, while a Sweep has been running longer than
/// [`SWEEP_WATCHDOG_AFTER`].
///
/// It cannot cancel anything: the hook is blocked in a subprocess inside Rust,
/// not in the interpreter, so `rquickjs`'s interrupt handler never gets a turn.
/// Turning "nothing converges and nobody knows why" into a log line naming the
/// Unit is the whole job.
///
/// Ends when the reconciler thread does, which drops the other end of `sweeps`.
fn watch_sweeps(sweeps: &mpsc::Receiver<()>) {
    while sweeps.recv().is_ok() {
        let started = Instant::now();
        while sweeps.recv_timeout(SWEEP_WATCHDOG_AFTER) == Err(RecvTimeoutError::Timeout) {
            tracing::error!(
                running_secs = started.elapsed().as_secs(),
                "a Sweep has not returned. Every other Unit waits for it"
            );
        }
    }
}

impl Drop for Reconciler {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(handle) = self.handle.take() {
            // A Sweep in flight is waited out rather than cut short: a hook is
            // half-way through changing the world and nothing can undo that
            // safely (ADR 0035).
            let _ = handle.join();
        }
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::jsx::JsxEvaluator;
    use std::collections::HashMap;
    use std::sync::{Arc, RwLock};

    /// The reconciler runtime diffs against its *own* evaluation, not the render
    /// runtime's, so it needs the Items grouped by the live `unit()` object that
    /// declared them — the object whose hooks it is about to call. Grouping by
    /// `__estoId` is not an option: that counter is a process-global static, so
    /// the two runtimes never agree on a number (ADR 0034).
    #[test]
    fn a_reconciler_runtime_groups_its_items_by_unit() {
        let evaluator = JsxEvaluator::new_reconciler(
            r#"
            const Light = unit({
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({ observe: () => [] }),
            });
            const Volume = unit({
              key: (i) => i.sink,
              value: (i) => i.level,
              reconciler: optativeSet({ observe: () => [] }),
            });
            export default function render() {
              return (
                <root>
                  <Light entity="light.desk" state="on" />
                  <panel><Light entity="light.hall" state="off" /></panel>
                  <Volume sink="analog" level={30} />
                </root>
              );
            }"#,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let batches = evaluator.eval_units(&HashMap::new()).unwrap();

        assert_eq!(batches.len(), 2, "one batch per Unit: got {batches:?}");
        assert_eq!(batches[0].unit_index, 0);
        assert_eq!(
            batches[0].items.len(),
            2,
            "both Lights belong to the same Unit, wherever they sit in the tree"
        );
        assert_eq!(batches[0].items[0]["entity"], "light.desk");
        assert_eq!(batches[0].items[1]["entity"], "light.hall");
        assert_eq!(batches[1].unit_index, 1);
        assert_eq!(batches[1].items[0]["sink"], "analog");
    }

    /// A hook takes the whole batch, not one Item — ADR 0033 makes batch the
    /// primitive, so a Unit that talks to an API can make one request for ten
    /// lights instead of ten requests.
    #[test]
    fn a_units_hook_is_called_with_the_whole_batch() {
        let evaluator = JsxEvaluator::new_reconciler(
            r#"
            globalThis.seen = null;
            const Light = unit({
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({ observe: () => [] }),
              enter: (items) => { globalThis.seen = items.map((i) => i.entity); },
            });
            export default function render() {
              return (
                <root>
                  <Light entity="light.desk" state="on" />
                  <Light entity="light.hall" state="off" />
                </root>
              );
            }"#,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let batches = evaluator.eval_units(&HashMap::new()).unwrap();
        let items = serde_json::Value::Array(batches[0].items.clone());
        let ran = evaluator.dispatch_unit_hook(batches[0].unit_index, "enter", "enterOne", &items);

        assert_eq!(ran, 2);
        assert_eq!(
            evaluator.unit_property(usize::MAX, "ignored"),
            None,
            "an out-of-range Unit is nothing to do, not a panic"
        );
    }

    /// `enterOne` is the per-Item spelling, and which one a Unit means cannot be
    /// guessed — `(p) => …` and `(ps) => …` are the same JavaScript. The name is
    /// the whole signal (ADR 0033).
    #[test]
    fn the_one_suffixed_hooks_are_called_per_item() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let source = format!(
            r#"
            const Light = unit({{
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({{ observe: () => [] }}),
              enterOne: (i) => sh`printf '%s\n' ${{i.entity}} >> {}`,
            }});
            export default function render() {{
              return (
                <root>
                  <Light entity="light.desk" state="on" />
                  <Light entity="light.hall" state="off" />
                </root>
              );
            }}"#,
            log.to_str().unwrap()
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.entered, 2);
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "light.desk\nlight.hall\n",
            "each Item its own call, in document order"
        );
    }

    /// A hook written per-Item and handed a batch reads `undefined` off an Array
    /// and runs a command with a missing argument. The guard turns that into an
    /// error that names the fix.
    #[test]
    fn a_per_item_hook_bound_to_the_batch_name_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let source = format!(
            r#"
            const Light = unit({{
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({{ observe: () => [] }}),
              enter: (i) => sh`printf '%s\n' ${{i.entity}} >> {}`,
            }});
            export default function render() {{
              return <root><Light entity="light.desk" state="on" /></root>;
            }}"#,
            log.to_str().unwrap()
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.entered, 0, "the hook threw rather than half-running");
        assert!(!log.exists(), "and nothing reached the world");
    }

    /// Defining both spellings is an authoring mistake with no sensible reading,
    /// so it fails rather than silently preferring one.
    #[test]
    fn a_unit_may_not_define_both_spellings_of_a_hook() {
        let evaluator = JsxEvaluator::new_reconciler(
            r#"
            const Light = unit({
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({ observe: () => [] }),
              enter: (items) => {},
              enterOne: (i) => {},
            });
            export default function render() {
              return <root><Light entity="light.desk" state="on" /></root>;
            }"#,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.entered, 0);
        assert!(!report.made_progress());
    }

    /// `update` gets the previous Item alongside the new one, as `esto`'s
    /// `update(new, old)` does — a Unit that has to compute a delta cannot do it
    /// from the desired value alone.
    #[test]
    fn update_carries_the_value_the_world_had_before() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        std::fs::write(&state, r#"[{"entity":"light.desk","state":"off"}]"#).unwrap();
        let source = format!(
            r#"
            const Light = unit({{
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({{ observe: () => JSON.parse(sh`cat {}`) }}),
              update: (pairs) =>
                pairs.forEach(({{ item, old }}) =>
                  sh`printf '%s->%s\n' ${{old.state}} ${{item.state}} >> {}`),
            }});
            export default function render() {{
              return <root><Light entity="light.desk" state="on" /></root>;
            }}"#,
            state.to_str().unwrap(),
            log.to_str().unwrap()
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.updated, 1);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "off->on\n");
    }

    /// `optativeJsonSet` has no `observe`, so tauler cannot know what the world
    /// holds. Left unguarded it looks like a permanently empty world and every
    /// Item enters on every Sweep (ADR 0035).
    #[test]
    fn a_unit_backed_by_optative_json_set_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let source = format!(
            r#"
            const Light = unit({{
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeJsonSet({{ file: "/tmp/nope.jsonl" }}),
              enter: (items) => sh`printf x >> {}`,
            }});
            export default function render() {{
              return <root><Light entity="light.desk" state="on" /></root>;
            }}"#,
            log.to_str().unwrap()
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert!(!report.made_progress(), "got {report:?}");
        assert!(
            !log.exists(),
            "no hook may run for a Unit tauler cannot observe"
        );
    }

    /// `observe` is the truth channel (ADR 0035): the reconciler asks the world
    /// what it holds rather than believing a hook's return value. It sits on the
    /// reconciler backend, not the Unit, and it is the one hook that has a real
    /// reason to shell out.
    #[test]
    fn a_units_observe_reports_the_world_and_may_shell_out() {
        let evaluator = JsxEvaluator::new_reconciler(
            r#"
            const Light = unit({
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({
                observe: () => [{ entity: sh`printf light.desk`, state: "on" }],
              }),
            });
            export default function render() {
              return <root><Light entity="light.desk" state="on" /></root>;
            }"#,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let batches = evaluator.eval_units(&HashMap::new()).unwrap();
        let observed = evaluator.observe(batches[0].unit_index).unwrap();

        assert_eq!(
            observed,
            serde_json::json!([{ "entity": "light.desk", "state": "on" }]),
            "observe must run in the runtime that has a shell"
        );
    }

    /// A whole Sweep in one turn: observe the world, diff it against what the
    /// layout declared, call the hooks the diff asks for. `light.hall` exists but
    /// holds the wrong value, `light.desk` does not exist yet, and `light.attic`
    /// exists but nobody declared it — one Item for each of the three hooks.
    #[test]
    fn a_sweep_enters_updates_and_exits_from_one_observation() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        std::fs::write(
            &state,
            r#"[{"entity":"light.hall","state":"off"},{"entity":"light.attic","state":"on"}]"#,
        )
        .unwrap();

        let source = light_layout(&state, &log, "");
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.entered, 1, "light.desk is not out there yet");
        assert_eq!(report.updated, 1, "light.hall is out there but off");
        assert_eq!(report.exited, 1, "nobody declared light.attic");
        assert!(report.made_progress());

        let mut lines: Vec<String> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        lines.sort();
        assert_eq!(
            lines,
            vec!["enter light.desk", "exit light.attic", "update light.hall"],
            "each hook must see the Items the diff put in its batch"
        );
    }

    /// Nothing to do is the steady state, and the Sweep has to say so — that is
    /// what decides whether the next one waits out the refresh interval (ADR 0035).
    #[test]
    fn a_sweep_that_matches_the_world_makes_no_progress() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        std::fs::write(
            &state,
            r#"[{"entity":"light.desk","state":"on"},{"entity":"light.hall","state":"on"}]"#,
        )
        .unwrap();

        let source = light_layout(&state, &log, "");
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert!(!report.made_progress(), "got {report:?}");
        assert!(!log.exists(), "no hook should have run");
    }

    /// `refreshInterval` is the whole scheduler. A Sweep that acted does not earn
    /// an earlier next turn — letting the outcome pick the cadence is what let a
    /// failing hook retry a hundred times a second.
    #[test]
    fn a_sweep_is_due_after_the_refresh_interval_whatever_it_did() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        let source = light_layout(&state, &log, "refreshInterval: 250,");

        std::fs::write(&state, "[]").unwrap();
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let busy = crate::units::sweep(&evaluator, &HashMap::new());
        assert!(busy.made_progress());
        assert_eq!(busy.next_sweep, std::time::Duration::from_millis(250));

        std::fs::write(
            &state,
            r#"[{"entity":"light.desk","state":"on"},{"entity":"light.hall","state":"on"}]"#,
        )
        .unwrap();
        let idle = crate::units::sweep(&evaluator, &HashMap::new());
        assert!(!idle.made_progress());
        assert_eq!(
            idle.next_sweep,
            std::time::Duration::from_millis(250),
            "same interval, whatever the last Sweep did"
        );
    }

    /// A Unit with no `exit` hook does not manage what it does not declare, and a
    /// diff full of Items it will never act on is not progress — without this, a
    /// Unit whose `observe` reports the whole world sweeps flat out forever.
    #[test]
    fn a_transition_with_no_hook_is_not_progress() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        std::fs::write(
            &state,
            r#"[{"entity":"light.desk","state":"on"},
                {"entity":"light.hall","state":"on"},
                {"entity":"light.someone.elses","state":"on"}]"#,
        )
        .unwrap();
        let source = light_layout(&state, &log, "")
            .lines()
            .filter(|l| !l.trim_start().starts_with("exit:"))
            .collect::<Vec<_>>()
            .join("\n");
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.exited, 0, "there is no exit hook to run: {report:?}");
        assert!(!report.made_progress());
        assert_eq!(report.next_sweep, crate::units::DEFAULT_REFRESH_INTERVAL);
    }

    /// A layout with no Units must cost nothing. The thread has to evaluate once
    /// to find that out — only the reconciler runtime can answer "are there
    /// Units?" — but re-evaluating a Unit-less layout every five seconds forever
    /// is 0.25% of a core spent on a question whose answer cannot change until
    /// the data does.
    #[test]
    fn a_layout_with_no_units_is_evaluated_once() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("evals");
        let source = format!(
            r#"export default function render() {{
                 sh`printf x >> {}`;
                 return <root />;
               }}"#,
            log.to_str().unwrap()
        );

        let reconciler = crate::units::Reconciler::spawn(
            source,
            serde_json::Value::Null,
            None,
            Arc::new(RwLock::new(HashMap::new())),
            None,
            Default::default(),
        );
        std::thread::sleep(std::time::Duration::from_millis(900));
        drop(reconciler);

        let evals = std::fs::read_to_string(&log).unwrap_or_default().len();
        eprintln!("EVALS={evals}");
        assert_eq!(
            evals, 1,
            "evaluated {evals} times with nothing to reconcile"
        );
    }

    /// A Unit declared next to the UI it drives must not disturb it. Before this,
    /// the Item became the panel's content, `build_element` demanded a string tag,
    /// and the whole panel failed to draw.
    #[test]
    fn an_item_inside_a_panel_leaves_the_panel_alone() {
        let evaluator = JsxEvaluator::new(
            r#"
            const Light = unit({
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({ observe: () => [] }),
            });
            export default function render() {
              return (
                <root>
                  <panel id="bar" anchor="top" width={100} height={20}>
                    <Light entity="light.desk" state="on" />
                    <div>hello</div>
                  </panel>
                </root>
              );
            }"#,
            serde_json::Value::Null,
            None,
        )
        .unwrap();
        let layout = evaluator.eval(&HashMap::new()).unwrap().layout;
        let surfaces = crate::parse_root_node(&layout).unwrap();

        assert_eq!(
            surfaces[0].content["type"], "div",
            "the Item is gone; the panel's real content is its first child: {}",
            surfaces[0].content
        );
        crate::parse_layout(&surfaces[0].content)
            .expect("a panel holding an Item must still lay out");
    }

    /// The thing everyone will write first: a bar button that flips a Unit's
    /// declared state. The click runs in the render runtime and writes a Store;
    /// unless the reconciler runtime reads the same store, the Unit never notices
    /// and the light never moves.
    #[test]
    fn the_reconciler_reads_the_bars_store() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        std::fs::write(&state, r#"[{"entity":"light.desk","state":"off"}]"#).unwrap();
        let source = format!(
            r#"
            import {{ store }} from "tauler";
            const lights = store({{ desk: false }});
            const Light = unit({{
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({{ observe: () => JSON.parse(sh`cat {}`) }}),
              updateOne: (i) => sh`printf '%s\n' ${{i.state}} >> {}`,
            }});
            export default function render() {{
              return (
                <root>
                  <Light entity="light.desk" state={{lights.desk ? "on" : "off"}} />
                </root>
              );
            }}"#,
            state.to_str().unwrap(),
            log.to_str().unwrap()
        );

        let bar = JsxEvaluator::new(&source, serde_json::Value::Null, None).unwrap();
        let reconciler = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            bar.state_handle(),
        )
        .unwrap();

        // Nothing asked for yet: the world is off and so is the declaration.
        assert!(!crate::units::sweep(&reconciler, &HashMap::new()).made_progress());

        // The bar flips it, exactly as an `on_click` would.
        bar.state_handle().lock().unwrap().set(
            "layout.jsx#lights",
            "desk",
            serde_json::json!(true),
        );

        let report = crate::units::sweep(&reconciler, &HashMap::new());

        assert_eq!(report.updated, 1, "the Unit must see the bar's Store");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "on\n");
    }

    /// The bar owns every Store. A hook that assigns to one is trying to report,
    /// and hooks do not report — the next `observe` is what says whether
    /// anything happened (ADR 0035).
    #[test]
    fn a_hook_may_not_write_to_a_store() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let source = format!(
            r#"
            import {{ store }} from "tauler";
            const lights = store({{ tried: false }});
            const Light = unit({{
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({{ observe: () => [] }}),
              enterOne: (i) => {{
                lights.tried = true;
                sh`printf x >> {}`;
              }},
            }});
            export default function render() {{
              return <root><Light entity="light.desk" state="on" /></root>;
            }}"#,
            log.to_str().unwrap()
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.entered, 0, "the assignment threw");
        assert!(!log.exists(), "and the hook got no further");
    }

    /// A Unit is declared next to the panels, and the render side has to ignore
    /// it: an Item is a statement about the world, not about the bar. Rendering
    /// one is not a thing, and failing to parse one would take the whole layout
    /// down with it.
    #[test]
    fn an_item_under_root_is_not_a_surface() {
        let evaluator = JsxEvaluator::new(
            r#"
            const Light = unit({
              key: (i) => i.entity,
              value: (i) => i.state,
              reconciler: optativeSet({ observe: () => [] }),
            });
            export default function render() {
              return (
                <root>
                  <Light entity="light.desk" state="on" />
                  <panel id="bar" anchor="top" width={1920} height={32} />
                </root>
              );
            }"#,
            serde_json::Value::Null,
            None,
        )
        .unwrap();
        let layout = evaluator.eval(&HashMap::new()).unwrap().layout;

        let surfaces = crate::parse_root_node(&layout).unwrap();

        assert_eq!(surfaces.len(), 1, "only the panel is a Surface");
        assert_eq!(surfaces[0].id, "bar");
    }

    /// The thread keeps sweeping on its own. It is given a world that never
    /// converges — `observe` always reports the light off, the layout always asks
    /// for it on — so a correct loop keeps calling `update` and a loop that
    /// sweeps once does not.
    #[test]
    fn the_reconciler_thread_sweeps_until_it_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let log = dir.path().join("log");
        std::fs::write(&state, r#"[{"entity":"light.desk","state":"off"}]"#).unwrap();
        // Short interval so the loop's cadence is what the test measures, not the
        // five-second default.
        let source = light_layout(&state, &log, "refreshInterval: 50,");

        let reconciler = crate::units::Reconciler::spawn(
            source,
            serde_json::Value::Null,
            None,
            Arc::new(RwLock::new(HashMap::new())),
            None,
            Default::default(),
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let updates = loop {
            let n = std::fs::read_to_string(&log)
                .map(|s| s.lines().filter(|l| l.starts_with("update")).count())
                .unwrap_or(0);
            if n >= 3 || std::time::Instant::now() > deadline {
                break n;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        drop(reconciler);

        assert!(
            updates >= 3,
            "the thread must keep sweeping while the world disagrees: saw {updates}"
        );
    }

    /// A Reconciler that has done its first Sweep and has nothing due for a minute.
    fn swept_reconciler(dir: &std::path::Path) -> crate::units::Reconciler {
        let state = dir.join("state.json");
        let log = dir.join("log");
        std::fs::write(&state, "[]").unwrap();
        let reconciler = crate::units::Reconciler::spawn(
            light_layout(&state, &log, "refreshInterval: 60000,"),
            serde_json::Value::Null,
            None,
            Arc::new(RwLock::new(HashMap::new())),
            None,
            Default::default(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !std::fs::read_to_string(&log).is_ok_and(|s| s.contains("enter light.hall")) {
            assert!(
                std::time::Instant::now() < deadline,
                "the first Sweep never happened"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The hook's log line lands just before the Sweep returns.
        std::thread::sleep(std::time::Duration::from_millis(300));
        reconciler
    }

    /// Runs itself again in a process of its own: the reconciler's threads are found
    /// by name, and other tests here start reconcilers too.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_idle_reconciler_does_not_wake_to_check_for_a_stop() {
        const ALONE: &str = "TAULER_TEST_IDLE_RECONCILER";
        if std::env::var_os(ALONE).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("units::tests::an_idle_reconciler_does_not_wake_to_check_for_a_stop")
                .env(ALONE, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stdout.contains("1 passed"),
                "{stdout}{stderr}"
            );
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let reconciler = swept_reconciler(dir.path());
        let tids: Vec<i32> = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .map(|task| task.unwrap().path())
            .filter(|task| {
                // The kernel cuts a thread's name to 15 bytes.
                std::fs::read_to_string(task.join("comm"))
                    .is_ok_and(|name| name.starts_with("tauler-reconcil"))
            })
            .map(|task| task.file_name().unwrap().to_str().unwrap().parse().unwrap())
            .collect();
        assert!(!tids.is_empty(), "no reconciler thread is running");

        let window = std::time::Duration::from_millis(600);
        let wakes = crate::test_support::sleeps_during(window, &tids);

        drop(reconciler);
        assert!(
            wakes <= 3,
            "the reconciler's threads woke {wakes} times in {window:?} with no Sweep due"
        );
    }

    #[test]
    fn dropping_a_reconciler_does_not_wait_out_the_interval() {
        let dir = tempfile::tempdir().unwrap();
        let reconciler = swept_reconciler(dir.path());

        let dropped = std::time::Instant::now();
        drop(reconciler);

        let took = dropped.elapsed();
        assert!(
            took < std::time::Duration::from_secs(1),
            "dropping the reconciler took {took:?}"
        );
    }

    /// The workspace Unit from `docs/content/docs/units.md`, with only
    /// its two shell commands swapped for a file read and a log write. The parts
    /// a reader can get wrong are under test: `value` as a *set* of workspaces
    /// rather than one number, and an app that is not running staying untouched
    /// because the Unit defines no `enter`.
    #[test]
    fn the_workspace_example_from_the_docs_works() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("tree.json");
        let moves = dir.path().join("moves");
        // Chromium is split across two workspaces; Slack is where it belongs;
        // Spotify is not running; Telegram is running but undeclared.
        std::fs::write(
            &tree,
            r#"[{"class":"Chromium","workspaces":[1,3]},
                {"class":"Slack","workspaces":[1]},
                {"class":"TelegramDesktop","workspaces":[10]}]"#,
        )
        .unwrap();

        let source = WORKSPACE_LAYOUT
            .replace("__TREE__", tree.to_str().unwrap())
            .replace("__MOVES__", moves.to_str().unwrap());
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.updated, 1, "only Chromium is misplaced: {report:?}");
        assert_eq!(
            report.entered, 0,
            "Spotify is not running and not our business"
        );
        assert_eq!(
            report.exited, 0,
            "Telegram is undeclared and there is no exit hook"
        );
        assert_eq!(std::fs::read_to_string(&moves).unwrap(), "Chromium 1\n");
    }

    /// The docs' workspace Unit, with `observe` reading a file and `updateOne`
    /// writing one instead of talking to i3.
    const WORKSPACE_LAYOUT: &str = r#"
        const WindowPlacement = unit({
          refreshInterval: 5000,

          key: (a) => a.class,
          value: (a) =>
            [...new Set(a.workspaces ?? [a.workspace])].map(Number).sort((x, y) => x - y),

          reconciler: optativeSet({ observe: () => JSON.parse(sh`cat __TREE__`) }),

          updateOne: (a) => sh`printf '%s %s\n' ${a.class} ${a.workspace} >> __MOVES__`,
        });

        const App = (p) => p;
        const Workspace = ({ num, children }) =>
          children.map((app) => <WindowPlacement class={app.class} workspace={num} />);

        export default function render() {
          return (
            <root>
              <Workspace num={1}>
                <App class="Chromium" />
                <App class="Slack" />
              </Workspace>
              <Workspace num={10}>
                <App class="Spotify" />
              </Workspace>
            </root>
          );
        }"#;

    /// The Home Assistant Unit from `docs/content/docs/units.md`, with
    /// only its `hass` helper swapped for one that reads and writes files. The
    /// parts a reader can get wrong — filtering `observe` down to the entities
    /// this Unit manages, and picking `turn_on` against `turn_off` — are the
    /// parts under test.
    #[test]
    fn the_home_assistant_example_from_the_docs_works() {
        let dir = tempfile::tempdir().unwrap();
        let states = dir.path().join("states.json");
        let calls = dir.path().join("calls");
        // Two lights this Unit manages, one it does not.
        std::fs::write(
            &states,
            r#"[{"entity_id":"light.desk","state":"off"},
                {"entity_id":"light.hall","state":"on"},
                {"entity_id":"light.someone.elses","state":"on"}]"#,
        )
        .unwrap();

        let source = HASS_LAYOUT
            .replace("__STATES__", states.to_str().unwrap())
            .replace("__CALLS__", calls.to_str().unwrap());
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(report.updated, 1, "only light.desk is wrong: {report:?}");
        assert_eq!(report.entered, 0);
        assert_eq!(report.exited, 0, "the stranger's light is not ours to exit");
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap().trim(),
            "/api/services/light/turn_on light.desk"
        );
    }

    /// The docs' rofi Unit from `docs/content/docs/units.md`'s
    /// "Rendering a config file" section — built on the global `ConfigFile`
    /// helper (`tauler_core::globals::JSX_GLOBALS_JS`), which is the case
    /// ADR 0033 punted on ("Config files are not this") and ADR 0040
    /// resolves as a Unit factory, not a new builtin.
    #[test]
    fn the_rofi_theme_example_from_the_docs_works() {
        let dir = tempfile::tempdir().unwrap();
        let theme = dir.path().join("tauler.rasi");

        let source = ROFI_LAYOUT.replace("__THEME__", theme.to_str().unwrap());
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let entering = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(entering.entered, 1, "the theme file does not exist yet");
        let written = std::fs::read_to_string(&theme).unwrap();
        assert!(
            written.contains("background-color: #221F2B;"),
            "got: {written}"
        );

        let settled = crate::units::sweep(&evaluator, &HashMap::new());
        assert!(
            !settled.made_progress(),
            "the file on disk already matches the declared content: {settled:?}"
        );

        std::fs::write(&theme, "* { background-color: #000000; }\n").unwrap();
        let drifted = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(
            drifted.updated, 1,
            "hand-edited away from the declared theme"
        );
        assert_eq!(std::fs::read_to_string(&theme).unwrap(), written);
    }

    /// `apply` is `ConfigFile`'s hook for a target that has to be told about a
    /// change, unlike rofi — the thing ADR 0033 left `enter`/`update` for, now
    /// reachable without hand-writing a Unit. It must fire on `enter` (the
    /// file did not exist) and again on `update` (it drifted), with the path
    /// and the text just written, and must not fire when a Sweep is a no-op.
    #[test]
    fn config_file_apply_hook_runs_after_every_write() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("theme.conf");
        let calls = dir.path().join("calls");

        let source = APPLY_LAYOUT
            .replace("__TARGET__", target.to_str().unwrap())
            .replace("__CALLS__", calls.to_str().unwrap());
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            format!("applied {} hello\n", target.to_str().unwrap()),
            "apply must run once, after enter wrote the file"
        );

        let settled = crate::units::sweep(&evaluator, &HashMap::new());
        assert!(!settled.made_progress());
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap().lines().count(),
            1,
            "a no-op Sweep must not re-apply"
        );

        std::fs::write(&target, "stale").unwrap();
        crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap().lines().count(),
            2,
            "apply must run again once the file drifts"
        );
    }

    /// `write()` succeeding is not the same as `apply()` succeeding: the file
    /// can already match `render()`'s output while `apply` failed on its own
    /// (a socket not up yet, a target not ready). Without tracking that
    /// separately, `observe()` re-reading the same file `write()` just wrote
    /// would make the next Sweep look converged and never retry `apply`.
    /// Proves the fix: a failing `apply` must not be silently treated as done
    /// once the file content alone matches.
    #[test]
    fn config_file_retries_apply_after_a_failure_even_though_the_file_already_matches() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("theme.conf");
        let calls = dir.path().join("calls");
        let fail_flag = dir.path().join("fail");

        std::fs::write(&fail_flag, "").unwrap();

        let source = format!(
            r#"
            const Theme = ConfigFile({{
              path: "{target}",
              render: () => "hello",
              apply: (path, content) => {{
                if (exists("{fail_flag}")) {{ throw new Error("apply failed"); }}
                sh`printf 'applied %s %s\n' ${{path}} ${{content}} >> {calls}`;
              }},
            }});
            export default function render() {{
              return <root><Theme /></root>;
            }}"#,
            target = target.to_str().unwrap(),
            fail_flag = fail_flag.to_str().unwrap(),
            calls = calls.to_str().unwrap(),
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let first = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(
            first.entered, 0,
            "the hook is counted as failed since apply threw, even though \
             the write already completed before the throw: {first:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "hello",
            "the write itself must still succeed even though apply throws afterward"
        );
        assert!(
            !calls.exists(),
            "apply threw before its own sh call could run"
        );

        std::fs::remove_file(&fail_flag).unwrap();
        let retry = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(
            retry.updated, 1,
            "file content alone already matches, but the applied marker was \
             never written last Sweep — must register as an update, not a no-op: {retry:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap().lines().count(),
            1,
            "apply must have actually run this time"
        );

        let settled = crate::units::sweep(&evaluator, &HashMap::new());
        assert!(
            !settled.made_progress(),
            "apply succeeded and the marker now matches — this Sweep must be a no-op: {settled:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap().lines().count(),
            1,
            "a converged Sweep must not re-apply"
        );
    }

    /// A fresh install with no prior `~/.config/<app>/` must not fail every Sweep —
    /// most apps only create their own config directory on first launch, which a
    /// `ConfigFile`-only setup never triggers.
    #[test]
    fn config_file_creates_its_parent_directory_if_missing() {
        let dir = tempfile::tempdir().unwrap();
        // Deliberately not created: `enterOne`'s first write must create it.
        let target = dir.path().join("nested").join("deep").join("theme.conf");

        let source = format!(
            r#"
            const Theme = ConfigFile({{ path: "{path}", render: () => "hello" }});
            export default function render() {{
              return <root><Theme /></root>;
            }}"#,
            path = target.to_str().unwrap(),
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello");
    }

    /// A `~/`-prefixed `path` must land under the real home directory, the
    /// same convention `expand_tilde` already gives `theme.file`, `fonts.extra`
    /// and a Service's `bin` (`src/config.rs`) — a shared component (like
    /// `dotfiles-tauler`'s `KittyConfig`) can write `path: "~/.config/..."`
    /// instead of hardcoding a specific user's home directory.
    #[test]
    fn config_file_expands_a_leading_tilde_in_path() {
        let _guard = crate::config::HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("HOME", dir.path()) };

        let source = r#"
            const Theme = ConfigFile({ path: "~/theme.conf", render: () => "hello" });
            export default function render() {
              return <root><Theme /></root>;
            }"#;
        let evaluator =
            JsxEvaluator::new_reconciler(source, serde_json::Value::Null, None, Default::default())
                .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("theme.conf")).unwrap(),
            "hello"
        );
    }

    /// The write must go through a temp-file-then-`mv` (`rename(2)` is atomic;
    /// `printf > path` in place is not — a reader can observe a partial write
    /// mid-truncate). Proven two ways: the final content is correct, and no
    /// `<path>.new.*` temp file is left behind in the directory afterward —
    /// leftover temp files would mean the `mv` step silently isn't running.
    #[test]
    fn config_file_writes_atomically_leaving_no_temp_file_behind() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("theme.conf");

        let source = format!(
            r#"
            const Theme = ConfigFile({{ path: "{path}", render: () => "hello" }});
            export default function render() {{
              return <root><Theme /></root>;
            }}"#,
            path = target.to_str().unwrap(),
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello");

        let leftover_temp_files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "theme.conf")
            .collect();
        assert!(
            leftover_temp_files.is_empty(),
            "atomic write left temp files behind: {leftover_temp_files:?}"
        );
    }

    /// `mode`, when given, must land on the file `ConfigFile` actually writes —
    /// proving it's applied to the temp file before the atomic rename, not lost
    /// in that swap, and not left as a follow-up step a reader could race.
    #[test]
    fn config_file_mode_chmods_the_written_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("secret.conf");

        let source = format!(
            r#"
            const Theme = ConfigFile({{ path: "{path}", render: () => "hello", mode: "600" }});
            export default function render() {{
              return <root><Theme /></root>;
            }}"#,
            path = target.to_str().unwrap(),
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");
        let perms = std::fs::metadata(&target).unwrap().permissions();
        assert_eq!(
            perms.mode() & 0o777,
            0o600,
            "mode: \"600\" must be applied to the written file"
        );
    }

    /// One `ConfigFile` whose `render` always throws must not stop any other
    /// `ConfigFile` on the same layout from writing correctly in the same
    /// Sweep — the property the real tauler desktop deployment (four
    /// independent rofi/kitty `ConfigFile`s reading a shared, non-atomically
    /// written JSON palette file) depends on for one bad Sweep to stay
    /// contained. Traced to `call_unit_projection` (`src/jsx.rs`), which
    /// already catches and logs a thrown exception per projection call
    /// rather than propagating it — this test demonstrates that guarantee
    /// end to end instead of only reasoning about it from the code.
    #[test]
    fn one_config_files_throwing_render_does_not_stop_the_others_in_the_same_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let good1 = dir.path().join("good1.conf");
        let good2 = dir.path().join("good2.conf");
        let bad = dir.path().join("bad.conf");
        let good3 = dir.path().join("good3.conf");

        let source = format!(
            r#"
            const Good1 = ConfigFile({{ path: "{good1}", render: () => "good1" }});
            const Good2 = ConfigFile({{ path: "{good2}", render: () => "good2" }});
            const Bad = ConfigFile({{
              path: "{bad}",
              render: () => {{ throw new Error("boom"); }},
            }});
            const Good3 = ConfigFile({{ path: "{good3}", render: () => "good3" }});

            export default function render() {{
              return <root><Good1 /><Good2 /><Bad /><Good3 /></root>;
            }}"#,
            good1 = good1.to_str().unwrap(),
            good2 = good2.to_str().unwrap(),
            bad = bad.to_str().unwrap(),
            good3 = good3.to_str().unwrap(),
        );
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        crate::units::sweep(&evaluator, &HashMap::new());

        assert_eq!(std::fs::read_to_string(&good1).unwrap(), "good1");
        assert_eq!(std::fs::read_to_string(&good2).unwrap(), "good2");
        assert_eq!(std::fs::read_to_string(&good3).unwrap(), "good3");
        assert!(
            !bad.exists(),
            "a throwing render must not produce a file, same as a template error"
        );
    }

    /// `renderTemplate` is the runtime half of the `tauler-configgen` design:
    /// a generated root component embeds its
    /// schema's own minijinja template as a string constant and calls
    /// `renderTemplate(source, data)` to turn collected Item data into the
    /// final config text. Proven here exactly as a generated component would
    /// use it — through `ConfigFile`, not as a standalone Rust unit test —
    /// because the whole point is that it works from inside the reconciler
    /// runtime a real layout file runs in.
    #[test]
    fn render_template_renders_a_minijinja_template_against_collected_item_data() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("tauler.rasi");

        let source = RENDER_TEMPLATE_LAYOUT.replace("__TARGET__", target.to_str().unwrap());
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");

        let written = std::fs::read_to_string(&target).unwrap();
        assert!(written.contains("* {"), "got: {written}");
        assert!(
            written.contains("background-color: #221F2B;"),
            "got: {written}"
        );
    }

    /// A syntax error in the template must surface as a clear thrown error at
    /// the point `renderTemplate` is called — not a panic, not a silent
    /// empty string — matching every other builtin's error-handling
    /// convention in this codebase (`sh`, for instance).
    #[test]
    fn render_template_throws_a_clear_error_on_a_malformed_template() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("tauler.rasi");
        let log = dir.path().join("log");

        let source = format!(
            r#"
            const Theme = ConfigFile({{
              path: "{}",
              render: () => renderTemplate("{{% for x in items %}}{{{{ x", {{ items: [] }}),
            }});
            export default function render() {{
              return <root><Theme /></root>;
            }}"#,
            target.to_str().unwrap(),
        );
        let _ = log; // unused, kept for a future assertion on logged output if needed
        let evaluator = JsxEvaluator::new_reconciler(
            &source,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert!(
            !target.exists(),
            "a template error must not produce a file: {report:?}"
        );
    }

    const RENDER_TEMPLATE_LAYOUT: &str = r##"
        const TEMPLATE = "{% for selector in selectors %}\n{{ selector.name }} {\n{% for prop in selector.properties %}    {{ prop.css_name }}: {{ prop.value }};\n{% endfor %}}\n{% endfor %}";

        const RofiTheme = ConfigFile({
          path: "__TARGET__",
          render: () => renderTemplate(TEMPLATE, {
            selectors: [
              {
                name: "*",
                properties: [
                  { css_name: "background-color", value: "#221F2B" },
                ],
              },
            ],
          }),
        });

        export default function render() {
          return <root><RofiTheme /></root>;
        }"##;

    /// The real end-to-end proof: the *actual* `tauler-configgen`
    /// generator's output, from the *actual* shipped schema covering the real user
    /// theme's full structure (compound selectors, an array-valued `children` property,
    /// padding/border shorthand), run through the *actual* reconciler runtime tauler's
    /// live binary uses — not a hand-simulated approximation of what codegen would
    /// produce. Colors are the real values from the current kitty theme (literal values,
    /// not `@variable` references — no reference type needed).
    #[test]
    fn the_real_generator_output_runs_end_to_end_against_the_real_reconciler() {
        let generated = tauler_configgen::generate(
            &tauler_configgen::parse(include_str!(
                "../tauler-configgen/examples/rofi-full-theme.schema.yaml"
            ))
            .expect("the shipped full-theme schema must parse"),
        );

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("tauler-test.rasi");

        let layout = format!(
            r##"
            {generated}

            const RofiTheme = ConfigFile({{
              path: "{path}",
              render: () => (
                <Rofi>
                  <Selector name="*">
                    <BackgroundColor value="#2c343a" />
                    <TextColor value="#e7dcc4" />
                    <Font value="JetBrains Mono 20" />
                  </Selector>
                  <Selector name="window">
                    <Location value="south" />
                    <Anchor value="south" />
                    <YOffset value="-5%" />
                    <Width value="70%" />
                    <Height value="70%" />
                    <Padding value="0" />
                    <Border value="2px solid" />
                    <BorderColor value="#EDC77A" />
                    <BackgroundColor value="#3a4145" />
                  </Selector>
                  <Selector name="mainbox">
                    <Padding value="16px" />
                    <Spacing value="12px" />
                    <Children value={{["inputbar", "message", "listview"]}} />
                  </Selector>
                  <Selector name="element selected">
                    <BackgroundColor value="#EDC77A" />
                    <TextColor value="#2c343a" />
                  </Selector>
                  <Selector name="button selected">
                    <BackgroundColor value="#EDC77A" />
                    <TextColor value="#2c343a" />
                  </Selector>
                </Rofi>
              ),
            }});

            export default function render() {{
              return <root><RofiTheme /></root>;
            }}"##,
            path = target.to_str().unwrap(),
        );

        let evaluator = JsxEvaluator::new_reconciler(
            &layout,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");

        let rasi = std::fs::read_to_string(&target).unwrap();
        assert!(rasi.contains("* {"), "got: {rasi}");
        assert!(rasi.contains("background-color: #2c343a;"), "got: {rasi}");
        assert!(rasi.contains("window {"), "got: {rasi}");
        assert!(rasi.contains("border: 2px solid;"), "got: {rasi}");
        assert!(rasi.contains("mainbox {"), "got: {rasi}");
        assert!(
            rasi.contains(r#"children: [ "inputbar", "message", "listview" ];"#),
            "got: {rasi}"
        );
        assert!(
            rasi.contains("element selected {"),
            "the compound selector must produce its own block: {rasi}"
        );
        assert!(rasi.contains("button selected {"), "got: {rasi}");
    }

    /// The same real-generator-output proof as the rofi test above, for the
    /// *other* shipped schema (`kitty-config.schema.yaml`) — until this
    /// test existed, a bad regex or a typo'd `directive:` in that schema
    /// could break the generated kitty settings file while every other test
    /// in the suite (including this crate's) stayed green, since nothing
    /// ran it against the real reconciler. Values mirror the real deployed
    /// `KittyConfig.jsx`.
    #[test]
    fn the_real_kitty_generator_output_runs_end_to_end_against_the_real_reconciler() {
        let generated = tauler_configgen::generate(
            &tauler_configgen::parse(include_str!(
                "../tauler-configgen/examples/kitty-config.schema.yaml"
            ))
            .expect("the shipped kitty-config schema must parse"),
        );

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("tauler-kitty-settings-test.conf");

        let layout = format!(
            r##"
            {generated}

            const KittyConfig = ConfigFile({{
              path: "{path}",
              render: () => (
                <KittySettings>
                  <FontFamily value="JetBrains Mono" />
                  <BoldFont value="auto" />
                  <ItalicFont value="auto" />
                  <BoldItalicFont value="auto" />
                  <AdjustLineHeight value="100%" />
                  <FontSize value="14" />
                  <AutoReloadConfig value="0.5" />
                  <ProgressBar value="top" />
                  <ScrollbackLines value="10000" />
                  <EnableAudioBell value="no" />
                  <ShellIntegration value="enabled" />
                  <Shell value="/home/kantord/.cargo/bin/enw shell" />
                  <RememberWindowSize value="no" />
                  <InitialWindowWidth value="830" />
                  <InitialWindowHeight value="700" />
                  <InactiveTextAlpha value="0.6" />
                  <RepaintDelay value="8" />
                  <InputDelay value="2" />
                  <AllowRemoteControl value="yes" />
                </KittySettings>
              ),
            }});

            export default function render() {{
              return <root><KittyConfig /></root>;
            }}"##,
            path = target.to_str().unwrap(),
        );

        let evaluator = JsxEvaluator::new_reconciler(
            &layout,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");

        let conf = std::fs::read_to_string(&target).unwrap();
        assert!(conf.contains("font_family JetBrains Mono"), "got: {conf}");
        assert!(conf.contains("font_size 14"), "got: {conf}");
        assert!(conf.contains("adjust_line_height 100%"), "got: {conf}");
        assert!(
            conf.contains("shell /home/kantord/.cargo/bin/enw shell"),
            "got: {conf}"
        );
        assert!(conf.contains("allow_remote_control yes"), "got: {conf}");
    }

    /// Same real-generator-output proof as the two tests above, for
    /// `rofi-config.schema.yaml` — the schema that replaced RofiConfig.jsx's
    /// hand-written template literal specifically to remove the
    /// unprincipled "why does kitty get validation and rofi's
    /// `configuration{}` doesn't" inconsistency a review panel flagged.
    /// Values mirror the real deployed `RofiConfig.jsx`.
    #[test]
    fn the_real_rofi_config_generator_output_runs_end_to_end_against_the_real_reconciler() {
        let generated = tauler_configgen::generate(
            &tauler_configgen::parse(include_str!(
                "../tauler-configgen/examples/rofi-config.schema.yaml"
            ))
            .expect("the shipped rofi-config schema must parse"),
        );

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("config-test.rasi");

        let layout = format!(
            r##"
            {generated}

            const RofiConfig = ConfigFile({{
              path: "{path}",
              render: () => (
                <RofiConfiguration>
                  <Modes value="combi,drun,run,window" />
                  <CombiModes value="window,drun" />
                  <Matching value="fuzzy" />
                  <Sort value="false" />
                  <ShowIcons value="true" />
                  <Terminal value="kitty" />
                  <WindowFormat value="{{c}}" />
                  <DrunDisplayFormat value="{{name}}" />
                  <DrunShowActions value="false" />
                  <DrunMatchFields value="name,generic,keywords" />
                  <DrunExcludeCategories value="Settings;System;Building;Debugger;IDE;Profiling;RevisionControl;Translation" />
                  <DisplayDrun value="❯" />
                  <DisplayRun value="❯" />
                  <DisplayWindow value="❯" />
                  <DisplayCombi value="❯" />
                  <ClickToExit value="true" />
                </RofiConfiguration>
              ),
            }});

            export default function render() {{
              return <root><RofiConfig /></root>;
            }}"##,
            path = target.to_str().unwrap(),
        );

        let evaluator = JsxEvaluator::new_reconciler(
            &layout,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");

        let conf = std::fs::read_to_string(&target).unwrap();
        assert!(conf.contains("configuration {"), "got: {conf}");
        assert!(
            conf.contains(r#"modes: "combi,drun,run,window";"#),
            "got: {conf}"
        );
        assert!(conf.contains("sort: false;"), "got: {conf}");
        assert!(conf.contains("click-to-exit: true;"), "got: {conf}");
        assert!(conf.contains(r#"@theme "theme""#), "got: {conf}");
    }

    /// The direct-import proof: a layout file can `import { ... } from
    /// './some.schema.yaml'` with no manual `tauler_configgen::generate()` step and no
    /// separate `*.generated.jsx` file at all — `SchemaAwareLoader` (`src/jsx.rs`)
    /// intercepts the import and codegens it right there, same as every other real
    /// end-to-end test in this file, just without the copy-paste-into-a-file step those
    /// tests still simulate by embedding `generated` directly into the layout string.
    /// This is what makes the manual "regenerate, then `cp` into chezmoi" workflow
    /// (`tauler-configgen/README.md`'s "No CLI" gap) unnecessary for real deployments:
    /// the schema file itself becomes the importable module.
    #[test]
    fn a_schema_yaml_file_is_directly_importable_with_no_generate_step() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("theme.schema.yaml"),
            include_str!("../tauler-configgen/examples/rofi-full-theme.schema.yaml"),
        )
        .unwrap();
        let target = dir.path().join("tauler-test.rasi");
        let layout_path = dir.path().join("layout.jsx");

        let layout = format!(
            r##"
            import {{ Rofi, Selector, BackgroundColor, TextColor }} from "./theme.schema.yaml";

            const RofiTheme = ConfigFile({{
              path: "{path}",
              render: () => (
                <Rofi>
                  <Selector name="*">
                    <BackgroundColor value="#2c343a" />
                    <TextColor value="#e7dcc4" />
                  </Selector>
                </Rofi>
              ),
            }});

            export default function render() {{
              return <root><RofiTheme /></root>;
            }}"##,
            path = target.to_str().unwrap(),
        );
        std::fs::write(&layout_path, &layout).unwrap();

        let evaluator = JsxEvaluator::new_reconciler(
            &layout,
            serde_json::Value::Null,
            Some(&dir.path().join("layout.jsx")),
            Default::default(),
        )
        .unwrap();

        let report = crate::units::sweep(&evaluator, &HashMap::new());
        assert_eq!(report.entered, 1, "got: {report:?}");

        let rasi = std::fs::read_to_string(&target).unwrap();
        assert!(rasi.contains("* {"), "got: {rasi}");
        assert!(rasi.contains("background-color: #2c343a;"), "got: {rasi}");
        assert!(rasi.contains("text-color: #e7dcc4;"), "got: {rasi}");
    }

    /// A schema file that fails to parse must surface as a clear load error at import
    /// time — not a panic, not silently empty output — matching every other builtin's
    /// error-handling convention in this codebase (`sh`, `renderTemplate`).
    #[test]
    fn importing_a_malformed_schema_yaml_file_is_a_clear_load_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("broken.schema.yaml"), "not: [valid, schema").unwrap();

        let layout = r#"
            import { Whatever } from "./broken.schema.yaml";
            export default function render() {
              return <root />;
            }"#;

        let result = JsxEvaluator::new_reconciler(
            layout,
            serde_json::Value::Null,
            Some(&dir.path().join("layout.jsx")),
            Default::default(),
        );

        assert!(
            result.is_err(),
            "a malformed schema.yaml import must fail evaluator construction, not panic \
             or silently produce an empty module"
        );
    }

    /// A twelve-line object-to-`.rasi` serialiser, used with the global
    /// `ConfigFile` helper. Neither `rasi()` nor `RofiTheme` is a tauler
    /// concept: the serialiser is ordinary JavaScript, and `ConfigFile` only
    /// composes builtins that already exist (`sh`, `read`, `exists`).
    const ROFI_LAYOUT: &str = r##"
        function rasi(sections) {
          return Object.entries(sections)
            .map(([name, props]) =>
              `${name} {\n` +
              Object.entries(props).map(([k, v]) => `    ${k}: ${v};`).join("\n") +
              "\n}"
            )
            .join("\n\n") + "\n";
        }

        const RofiTheme = ConfigFile({
          path: "__THEME__",
          render: () =>
            rasi({
              "*": { "background-color": "#221F2B", "text-color": "#E9E4DA" },
              window: { width: "480px" },
            }),
        });

        export default function render() {
          return <root><RofiTheme /></root>;
        }"##;

    /// A `ConfigFile` with an `apply` hook that logs its arguments, so the
    /// call — and only one call per write — is checkable from outside.
    const APPLY_LAYOUT: &str = r#"
        const Theme = ConfigFile({
          path: "__TARGET__",
          render: () => "hello",
          apply: (path, content) => sh`printf 'applied %s %s\n' ${path} ${content} >> __CALLS__`,
        });

        export default function render() {
          return <root><Theme /></root>;
        }"#;

    /// Builds a layout from [`LIGHT_LAYOUT`], pointed at this test's files and
    /// with `extra` spliced into the `unit()` call.
    fn light_layout(state: &std::path::Path, log: &std::path::Path, extra: &str) -> String {
        LIGHT_LAYOUT
            .replace("__STATE__", state.to_str().unwrap())
            .replace("__LOG__", log.to_str().unwrap())
            .replace("__EXTRA__", extra)
    }

    /// The docs' Home Assistant Unit, verbatim apart from `hass`.
    const HASS_LAYOUT: &str = r#"
        const MINE = ["light.desk", "light.hall"];

        const hass = (path, body) =>
          body
            ? sh`printf '%s %s\n' ${path} ${body.entity_id} >> __CALLS__`
            : sh`cat __STATES__`;

        const Light = unit({
          refreshInterval: 5000,

          key: (light) => light.entity,
          value: (light) => light.state,

          reconciler: optativeSet({
            observe: () =>
              JSON.parse(hass("/api/states"))
                .filter((s) => MINE.includes(s.entity_id))
                .map((s) => ({ entity: s.entity_id, state: s.state })),
          }),

          enterOne: (light) => apply(light),
          updateOne: (light) => apply(light),
        });

        function apply(light) {
          hass(`/api/services/light/turn_${light.state === "on" ? "on" : "off"}`, {
            entity_id: light.entity,
          });
        }

        export default function render() {
          return (
            <root>
              <Light entity="light.desk" state="on" />
              <Light entity="light.hall" state="on" />
            </root>
          );
        }"#;

    /// A Unit whose `observe` reads a file and whose hooks append to a log, so a
    /// Sweep's effects are checkable from outside the runtime.
    const LIGHT_LAYOUT: &str = r#"
        const Light = unit({
          __EXTRA__
          key: (i) => i.entity,
          value: (i) => i.state,
          reconciler: optativeSet({ observe: () => JSON.parse(sh`cat __STATE__`) }),
          enter: (items) => items.forEach((i) => sh`printf 'enter %s\n' ${i.entity} >> __LOG__`),
          update: (pairs) =>
            pairs.forEach(({ item }) => sh`printf 'update %s\n' ${item.entity} >> __LOG__`),
          exit: (items) => items.forEach((i) => sh`printf 'exit %s\n' ${i.entity} >> __LOG__`),
        });
        export default function render() {
          return (
            <root>
              <Light entity="light.desk" state="on" />
              <Light entity="light.hall" state="on" />
            </root>
          );
        }"#;

    /// The authoring layer ADR 0033 promises: a component that reads its children
    /// and fills in the prop they have in common. `<Workspace num={1}>` is not a
    /// tauler feature and not a second authoring system — it is a function that
    /// returns Items, the same way `<I3Layout>` is a function that returns Panels.
    #[test]
    fn a_component_can_group_items_and_fill_in_their_props() {
        let evaluator = JsxEvaluator::new_reconciler(
            r#"
            const Managed = unit({
              key: (a) => a.class,
              value: (a) => a.workspace,
              reconciler: optativeSet({ observe: () => [] }),
            });
            const App = (p) => p;
            const Workspace = ({ num, children }) =>
              children.map((c) => <Managed class={c.class} workspace={num} />);
            export default function render() {
              return (
                <root>
                  <Workspace num={1}>
                    <App class="Chromium" />
                    <App class="Slack" />
                  </Workspace>
                  <Workspace num={10}><App class="Spotify" /></Workspace>
                </root>
              );
            }"#,
            serde_json::Value::Null,
            None,
            Default::default(),
        )
        .unwrap();
        let batches = evaluator.eval_units(&HashMap::new()).unwrap();

        assert_eq!(batches.len(), 1, "one Unit, however the layout groups it");
        assert_eq!(
            batches[0].items,
            vec![
                serde_json::json!({ "class": "Chromium", "workspace": 1 }),
                serde_json::json!({ "class": "Slack", "workspace": 1 }),
                serde_json::json!({ "class": "Spotify", "workspace": 10 }),
            ],
            "each child inherits its Workspace's number"
        );
    }
}
