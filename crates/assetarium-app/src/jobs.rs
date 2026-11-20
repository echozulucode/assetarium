//! Background jobs (§19.5.8): `analyze` and `thumbs` from `asset_catalog`, one at a time each,
//! budget-free, cancellable between files, emitting `JobProgress` at most 4 times a second and a
//! `CatalogChanged` when the index generation moves. Owner: WP-61.
//!
//! A job runs on its own thread through a [`JobRunner`]. The app's runner (in `commands.rs`) plans
//! the job once (`analysis::analyze_plan` / `PreviewService::warm_plan`) and then steps through
//! the plan in budgeted chunks (`analyze_step` / `warm_step`, contract v5 §19.24.1), checking the
//! cancel flag between chunks: a step takes no cancel token, so a chunk is the unit of
//! cancellation (§19.5.8 "between files" holds within one chunk's budget). Each step resumes at
//! the plan's cursor, and progress `done` / `total` are cumulative over the whole job. A canceled
//! analysis job is still finished (`analyze_finish`), so the index syncs once for the rows it
//! wrote. Tests pass runners that check [`JobCtx::canceled`] between fake files.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::analysis::Progress;
use parking_lot::Mutex;

use crate::dto::JobStatus;
use crate::AppError;

/// Job names, in the order `status` lists them.
pub const JOB_NAMES: [&str; 2] = ["analyze", "thumbs"];

/// The catalog-management job (WP-68: add a pack, then analyze, thumbnails and classify it). It is
/// started by `add_pack`, never by `start_job`, and `status` lists it only once it has run.
pub const PACK_JOB: &str = "pack";

/// The pack-update job (WP-69): staging a new release (hashing in chunks, the catalog unchanged),
/// or applying a staged one and then analyzing, rendering and classifying the pack. Started by
/// `stage_update` / `apply_update`, never by `start_job`; listed once it has run. Its terminal
/// message starts with `staged ` after a staging and `applied ` (or `nothing to apply`) after an
/// apply.
pub const UPDATE_JOB: &str = "update";

/// Every job slot.
const ALL_JOBS: [&str; 4] = ["analyze", "thumbs", PACK_JOB, UPDATE_JOB];

/// At most 4 progress events a second (the terminal event is always sent).
pub const MIN_EVENT_GAP: Duration = Duration::from_millis(250);

/// What a runner sees: the cancel flag and a progress callback (callable from any thread).
pub struct JobCtx {
    cancel: Arc<AtomicBool>,
    progress: Box<dyn Fn(&Progress) + Send + Sync>,
}

impl JobCtx {
    pub fn canceled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn progress(&self, p: &Progress) {
        (self.progress)(p)
    }
}

/// Runs job `name` to its end on the job thread: `Ok(message)` or the error that failed it.
pub type JobRunner = Arc<dyn Fn(&str, &JobCtx) -> Result<Option<String>, AppError> + Send + Sync>;

/// Receives every status the job emits (start, throttled progress, end).
pub type JobEmit = Arc<dyn Fn(&JobStatus) + Send + Sync>;

struct Slot {
    status: JobStatus,
    cancel: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub struct Jobs {
    slots: Arc<Mutex<BTreeMap<&'static str, Slot>>>,
}

fn idle(job: &str) -> JobStatus {
    JobStatus {
        job: job.to_owned(),
        state: "idle".into(),
        done: 0,
        total: 0,
        pack: None,
        message: None,
    }
}

fn job_name(job: &str) -> Result<&'static str, AppError> {
    ALL_JOBS.iter().copied().find(|j| *j == job).ok_or_else(|| {
        AppError::new(
            "invalid",
            format!(
                "unknown job `{}`; use analyze, thumbs, pack or update",
                job.chars().take(32).collect::<String>()
            ),
        )
    })
}

impl Default for Jobs {
    fn default() -> Self {
        Self::new()
    }
}

impl Jobs {
    pub fn new() -> Jobs {
        let mut m = BTreeMap::new();
        for j in ALL_JOBS {
            m.insert(
                j,
                Slot {
                    status: idle(j),
                    cancel: Arc::new(AtomicBool::new(false)),
                    thread: None,
                },
            );
        }
        Jobs {
            slots: Arc::new(Mutex::new(m)),
        }
    }

    /// `analyze` and `thumbs` always; `pack` and `update` once they have run (WP-68, WP-69).
    pub fn status(&self) -> Vec<JobStatus> {
        let s = self.slots.lock();
        ALL_JOBS
            .iter()
            .filter(|j| JOB_NAMES.contains(j) || s[*j].status.state != "idle")
            .map(|j| s[j].status.clone())
            .collect()
    }

    /// A job is running (the background refresher slows down then, WP-65 H1).
    pub fn any_running(&self) -> bool {
        self.slots
            .lock()
            .values()
            .any(|s| s.status.state == "running")
    }

    pub fn get(&self, job: &str) -> Result<JobStatus, AppError> {
        let j = job_name(job)?;
        Ok(self.slots.lock()[j].status.clone())
    }

    /// Start `job` unless it is running (then its current status is returned). `after` runs on
    /// the job thread once the runner returned, before the terminal event (the app refreshes the
    /// index snapshot there, which emits `CatalogChanged` when the generation moved).
    pub fn start(
        &self,
        job: &str,
        runner: JobRunner,
        emit: JobEmit,
        after: Box<dyn FnOnce() + Send>,
    ) -> Result<JobStatus, AppError> {
        let j = job_name(job)?;
        let mut slots = self.slots.lock();
        let slot = slots.get_mut(j).expect("every job has a slot");
        if slot.status.state == "running" {
            return Ok(slot.status.clone());
        }
        if let Some(t) = slot.thread.take() {
            let _ = t.join(); // finished: its terminal state is already recorded
        }
        let cancel = Arc::new(AtomicBool::new(false));
        slot.cancel = cancel.clone();
        slot.status = JobStatus {
            state: "running".into(),
            ..idle(j)
        };
        let started = slot.status.clone();

        let slots_t = self.slots.clone();
        // (last emit time, latest status) shared by the progress callback.
        let throttle = Arc::new(Mutex::new(Some(Instant::now())));
        emit(&started);
        let progress = {
            let (slots, emit, throttle) = (slots_t.clone(), emit.clone(), throttle.clone());
            move |p: &Progress| {
                let st = {
                    let mut s = slots.lock();
                    let slot = s.get_mut(j).expect("slot");
                    if slot.status.state != "running" {
                        return;
                    }
                    slot.status.done = p.done;
                    slot.status.total = p.total;
                    slot.status.pack = p.pack.clone();
                    slot.status.message = (!p.stage.is_empty()).then(|| p.stage.clone());
                    slot.status.clone()
                };
                let mut last = throttle.lock();
                if last.is_none_or(|t| t.elapsed() >= MIN_EVENT_GAP) {
                    *last = Some(Instant::now());
                    drop(last);
                    emit(&st);
                }
            }
        };
        let ctx = JobCtx {
            cancel: cancel.clone(),
            progress: Box::new(progress),
        };
        let thread = std::thread::Builder::new()
            .name(format!("job-{j}"))
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runner(j, &ctx)))
                        .unwrap_or_else(|p| {
                            Err(AppError::new(
                                "error",
                                format!("job panicked: {}", crate::thumbs::panic_text(&p)),
                            ))
                        });
                after();
                let st = {
                    let mut s = slots_t.lock();
                    let slot = s.get_mut(j).expect("slot");
                    let canceled = slot.cancel.load(Ordering::Relaxed);
                    match result {
                        Ok(msg) => {
                            slot.status.state = if canceled { "canceled" } else { "done" }.into();
                            slot.status.message = msg;
                        }
                        Err(e) => {
                            slot.status.state = if canceled { "canceled" } else { "failed" }.into();
                            slot.status.message = Some(e.message);
                        }
                    }
                    slot.status.clone()
                };
                emit(&st);
            })
            .map_err(|e| AppError::new("error", format!("cannot start job: {e}")))?;
        slot.thread = Some(thread);
        Ok(started)
    }

    /// Ask a running job to stop at its next file (or chunk) boundary.
    pub fn cancel(&self, job: &str) -> Result<JobStatus, AppError> {
        let j = job_name(job)?;
        let s = self.slots.lock();
        let slot = &s[j];
        if slot.status.state == "running" {
            slot.cancel.store(true, Ordering::Relaxed);
        }
        Ok(slot.status.clone())
    }

    /// Cancel everything and wait for the threads until `deadline`.
    pub fn shutdown(&self, deadline: Instant) {
        let threads: Vec<_> = {
            let mut s = self.slots.lock();
            s.values_mut()
                .filter_map(|slot| {
                    slot.cancel.store(true, Ordering::Relaxed);
                    slot.thread.take()
                })
                .collect()
        };
        for t in threads {
            while !t.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}
