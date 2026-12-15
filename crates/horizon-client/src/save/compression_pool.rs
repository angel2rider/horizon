//! Persistent background worker pool for parallel chunk compression and NBT encoding.
use std::{
    collections::VecDeque,
    io,
    ops::Range,
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use horizon_core::nbt::Limits;
use horizon_world::{compression::Compression, region::ChunkRecord};

use super::Record;

/// Minimum chunk count where multithreading amortizes synchronization overhead.
/// Matches the original `CHUNKS_PER_HELPER` threshold on main.
const MIN_PARALLEL_CHUNKS: usize = 4;

/// Blocks aimed for per participant (workers plus the caller, which also
/// helps drain the batch): enough blocks to balance unequal record costs,
/// without an atomic claim per record.
const CLAIMS_PER_PARTICIPANT: usize = 4;
/// The most records one claim takes, so the last claim cannot strand a
/// long tail on one participant while the others idle.
const MAX_CLAIM_BLOCK: usize = 16;

fn claim_block(count: usize, workers: usize) -> usize {
    if count == 0 || workers == 0 {
        return 1;
    }
    let participants = workers
        .saturating_add(1)
        .saturating_mul(CLAIMS_PER_PARTICIPANT);
    count.div_ceil(participants).clamp(1, MAX_CLAIM_BLOCK)
}

struct Batch {
    work: Box<dyn Fn(usize) + Send + Sync>,
    count: usize,
    claim: usize,
    next: AtomicUsize,
    remaining: AtomicUsize,
    done_lock: Mutex<bool>,
    done: Condvar,
}

struct Inner {
    queue: Mutex<VecDeque<Arc<Batch>>>,
    wake: Condvar,
    shutdown: AtomicBool,
}

pub struct CompressionPool {
    inner: Arc<Inner>,
    workers: usize,
}

impl Drop for CompressionPool {
    fn drop(&mut self) {
        self.inner.shutdown.store(true, Ordering::Relaxed);
        self.inner.wake.notify_all();
    }
}

static POOL: OnceLock<CompressionPool> = OnceLock::new();

pub fn pool() -> &'static CompressionPool {
    POOL.get_or_init(|| {
        let workers = std::env::var("HORIZON_SAVE_THREADS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or_else(|| {
                horizon_threads::sizing::for_pool(horizon_threads::sizing::Pool::SaveCompression)
            });
        CompressionPool::new(workers)
    })
}

impl CompressionPool {
    pub fn new(workers: usize) -> Self {
        let inner = Arc::new(Inner {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            shutdown: AtomicBool::new(false),
        });
        for i in 0..workers {
            let worker_weak = Arc::downgrade(&inner);
            // `Record::tag()` can enter a wasm mod, which needs the guest stack.
            let _ =
                horizon_guest_stack::spawn(format!("horizon-save-compression-{i}"), move || {
                    worker_loop(worker_weak)
                });
        }
        Self { inner, workers }
    }

    pub fn workers(&self) -> usize {
        self.workers
    }

    pub fn run(&self, count: usize, work: impl Fn(usize) + Send + Sync + 'static) {
        if count == 0 {
            return;
        }
        if count == 1 || self.workers == 0 {
            work(0);
            return;
        }
        let batch = Arc::new(Batch {
            work: Box::new(work),
            count,
            claim: claim_block(count, self.workers),
            next: AtomicUsize::new(0),
            remaining: AtomicUsize::new(count),
            done_lock: Mutex::new(false),
            done: Condvar::new(),
        });
        {
            let mut queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.push_back(Arc::clone(&batch));
            self.inner.wake.notify_all();
        }
        while let Some(range) = next_block(&batch) {
            run_block(&batch, range);
        }
        let mut finished = batch.done_lock.lock().unwrap_or_else(|e| e.into_inner());
        while !*finished {
            finished = batch.done.wait(finished).unwrap_or_else(|e| e.into_inner());
        }
        let mut queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = queue.iter().position(|b| Arc::ptr_eq(b, &batch)) {
            queue.remove(pos);
        }
    }
}

fn next_block(batch: &Batch) -> Option<Range<usize>> {
    let start = batch.next.fetch_add(batch.claim, Ordering::Relaxed);
    if start >= batch.count {
        return None;
    }
    Some(start..(start + batch.claim).min(batch.count))
}

fn run_block(batch: &Arc<Batch>, range: Range<usize>) {
    struct Guard<'a>(&'a Arc<Batch>, usize);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            // One subtraction for the whole claimed block, taken even when
            // the work panics part-way through it, so the batch can finish.
            if self.1 > 0 && self.0.remaining.fetch_sub(self.1, Ordering::SeqCst) == self.1 {
                let mut finished = self.0.done_lock.lock().unwrap_or_else(|e| e.into_inner());
                *finished = true;
                self.0.done.notify_all();
            }
        }
    }
    let _guard = Guard(batch, range.len());
    for i in range {
        (batch.work)(i);
    }
}

fn worker_loop(weak_inner: Weak<Inner>) {
    let mut release_seen = horizon_threads::release_seen();
    loop {
        let batch = {
            let inner = match weak_inner.upgrade() {
                Some(inner) => inner,
                None => return,
            };
            let mut queue = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            while queue.is_empty() && !inner.shutdown.load(Ordering::Relaxed) {
                let (next, wait) = inner
                    .wake
                    .wait_timeout(queue, horizon_threads::RELEASE_POLL)
                    .unwrap_or_else(|e| e.into_inner());
                queue = next;
                // Give back what the server freed into this thread's heap
                // when it asks (`release_everywhere`).
                if wait.timed_out() && horizon_threads::release_asked(&mut release_seen) {
                    drop(queue);
                    horizon_threads::release_free_memory();
                    queue = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                }
            }
            if inner.shutdown.load(Ordering::Relaxed) && queue.is_empty() {
                return;
            }
            queue.front().cloned()
        };
        if let Some(batch) = batch {
            let mut did_work = false;
            while let Some(range) = next_block(&batch) {
                did_work = true;
                run_block(&batch, range);
            }
            // Asked while batches keep coming (no gap for the timed check
            // above): give it back between two.
            if horizon_threads::release_asked(&mut release_seen) {
                horizon_threads::release_free_memory();
            }
            if !did_work && let Some(inner) = weak_inner.upgrade() {
                let mut queue = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(front) = queue.front()
                    && Arc::ptr_eq(front, &batch)
                    && front.next.load(Ordering::Relaxed) >= front.count
                {
                    queue.pop_front();
                }
            }
        }
    }
}

pub fn compress_records_with_pool(
    records: &[((i32, i32), &Record)],
    timestamp: u32,
    pool: &CompressionPool,
) -> Vec<io::Result<Option<ChunkRecord>>> {
    let count = records.len();
    if count == 0 {
        return Vec::new();
    }
    let compression = Compression::selected();
    let compress = move |record: &Record| {
        if let Record::Chunk(_, encoding, _) | Record::Proto(_, encoding) = record {
            encoding
                .biomes
                .ensure_saveable()
                .map_err(io::Error::other)?;
        }
        record
            .tag()
            .map(|tag| ChunkRecord::from_nbt(&tag, compression, timestamp, Limits::saved()))
            .transpose()
    };
    if count < MIN_PARALLEL_CHUNKS || pool.workers() == 0 {
        return records.iter().map(|(_, r)| compress(r)).collect();
    }
    let records_arc: Arc<[Record]> = records.iter().map(|(_, r)| (*r).clone()).collect();
    // One result slot per record, each behind its own lock. A claimed block
    // writes disjoint slots, so publishing a record never waits on a lock
    // another worker holds for a different record.
    let slots: Arc<[Mutex<Option<io::Result<Option<ChunkRecord>>>>]> =
        Arc::from((0..count).map(|_| Mutex::new(None)).collect::<Vec<_>>());

    let recs = Arc::clone(&records_arc);
    let res_slots = Arc::clone(&slots);
    pool.run(count, move |i| {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compress(&recs[i])))
            .unwrap_or_else(|_| Err(io::Error::other("chunk compression worker panicked")));
        *res_slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
    });

    slots
        .iter()
        .map(|slot| {
            slot.lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .unwrap_or_else(|| Err(io::Error::other("compression slot unpopulated")))
        })
        .collect()
}

pub fn compress_records(
    records: &[((i32, i32), &Record)],
    timestamp: u32,
) -> Vec<io::Result<Option<ChunkRecord>>> {
    compress_records_with_pool(records, timestamp, pool())
}

/// `Compression::selected()` is one setting for the whole test process. A
/// test that reads it more than once (two compressions compared, or one
/// compared with the codec it reports) holds this for reading; the test that
/// switches it holds it for writing, so the codec never changes between the
/// reads (#18772).
#[cfg(test)]
pub(super) static SELECTED_CODEC: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// A read hold on [`SELECTED_CODEC`]: the selected codec stays as it is
/// until the guard drops.
#[cfg(test)]
pub(super) fn holding_selected_codec() -> std::sync::RwLockReadGuard<'static, ()> {
    SELECTED_CODEC
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
