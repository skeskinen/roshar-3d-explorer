//! Background baking of terrain tiles: independent worker threads on one shared priority list.
//!
//! The render thread publishes the complete list of missing tiles every frame, most urgent first.
//! Workers always take the current head, so there are no batches to wait for, and anything that
//! dropped off the list is cancelled, including tiles that are already being baked.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use roshar_pack::NodeId;
use web_time::Instant;

/// Finished tiles waiting for upload before workers pause.
const MAX_DONE: usize = 48;

struct State<T> {
    /// Most urgent last.
    queue: Vec<NodeId>,
    in_flight: HashMap<NodeId, Arc<AtomicBool>>,
    done: Vec<(NodeId, T)>,
    // Reuse finished payloads. Allocating a new one requires the spare list to
    // be empty, so this is bounded by the work in flight, done and uploading.
    spare: Vec<T>,
    shutdown: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    wake: Condvar,
    baked: AtomicU64,
    cancelled: AtomicU64,
    busy_ns: AtomicU64,
}

/// Totals since the start.
#[derive(Clone, Copy, Debug, Default)]
pub struct PoolStats {
    pub baked: u64,
    pub cancelled: u64,
    pub busy_ms: f64,
}

pub struct BakePool<T: Send + 'static> {
    shared: Arc<Shared<T>>,
    bake: Arc<Bake<T>>,
}

impl<T: Send + 'static> Drop for BakePool<T> {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.state.lock() {
            s.shutdown = true;
            s.in_flight
                .values()
                .for_each(|c| c.store(true, Ordering::Relaxed));
        }
        self.shared.wake.notify_all();
    }
}

impl<T: Send + 'static> BakePool<T> {
    /// `bake` returns `None` once the flag it is given turns true. Without workers, `work` has to be called.
    pub fn new(
        workers: usize,
        bake: impl Fn(NodeId, &AtomicBool, Option<T>) -> Option<T> + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: Vec::new(),
                in_flight: HashMap::new(),
                done: Vec::with_capacity(MAX_DONE),
                spare: Vec::with_capacity(MAX_DONE),
                shutdown: false,
            }),
            wake: Condvar::new(),
            baked: AtomicU64::new(0),
            cancelled: AtomicU64::new(0),
            busy_ns: AtomicU64::new(0),
        });
        let bake: Arc<Bake<T>> = Arc::new(bake);
        for i in 0..workers {
            let (shared, bake) = (shared.clone(), bake.clone());
            std::thread::Builder::new()
                .name(format!("roshar-tiles-{i}"))
                .spawn(move || while bake_one(&shared, &*bake, true) {})
                .expect("spawn tile worker");
        }
        Self { shared, bake }
    }

    /// Bake one tile here and now, for programs without threads. False if there was nothing to do.
    pub fn work(&self) -> bool {
        bake_one(&self.shared, &*self.bake, false)
    }

    /// Replace the list of missing tiles (most urgent first) and cancel everything not on it.
    /// If a worker holds the queue, the next frame publishes a fresh list.
    pub fn try_publish(&self, wanted: &[NodeId]) -> bool {
        let Ok(mut s) = self.shared.state.try_lock() else {
            return false;
        };
        let s = &mut *s;
        if !s.in_flight.is_empty() {
            let keep: HashSet<&NodeId> = wanted.iter().collect();
            for (id, cancel) in &s.in_flight {
                if !keep.contains(id) {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        s.queue.clear();
        s.queue.extend(wanted.iter().rev().filter(|id| {
            // A cancelled tile may be wanted again before its worker noticed; let it be redone.
            s.in_flight
                .get(id)
                .is_none_or(|c| c.load(Ordering::Relaxed))
                && !s.done.iter().any(|d| d.0 == **id)
        }));
        if !s.queue.is_empty() {
            self.shared.wake.notify_all();
        }
        true
    }

    /// Exchange the last upload for up to `max` finished tiles, oldest first.
    /// On contention leave both batches intact and retry next frame.
    pub fn try_exchange(&self, batch: &mut Vec<T>, max: usize) -> bool {
        let Ok(mut s) = self.shared.state.try_lock() else {
            return false;
        };
        s.spare.append(batch);
        let n = s.done.len().min(max);
        batch.extend(s.done.drain(..n).map(|(_, t)| t));
        if n > 0 && !s.queue.is_empty() {
            self.shared.wake.notify_all();
        }
        true
    }

    /// Take the most urgent tile to be baked elsewhere. It has to be handed in with `give`.
    pub fn take(&self) -> Option<NodeId> {
        take(&self.shared, false).map(|(id, ..)| id)
    }

    pub fn give(&self, id: NodeId, tile: Option<T>) {
        give(&self.shared, id, tile);
    }

    pub fn stats(&self) -> PoolStats {
        PoolStats {
            baked: self.shared.baked.load(Ordering::Relaxed),
            cancelled: self.shared.cancelled.load(Ordering::Relaxed),
            busy_ms: self.shared.busy_ns.load(Ordering::Relaxed) as f64 / 1e6,
        }
    }
}

type Bake<T> = dyn Fn(NodeId, &AtomicBool, Option<T>) -> Option<T> + Send + Sync;

/// A tile to bake, the flag that cancels it, and a finished payload to reuse.
type Taken<T> = (NodeId, Arc<AtomicBool>, Option<T>);

/// The most urgent tile. `None` when there is none and it should not `wait`, or at the end.
fn take<T>(shared: &Shared<T>, wait: bool) -> Option<Taken<T>> {
    let mut s = shared.state.lock().ok()?;
    loop {
        if s.shutdown {
            return None;
        }
        if s.done.len() < MAX_DONE
            && let Some(id) = s.queue.pop()
        {
            // Another worker is still abandoning it, or finished it after all. In the first
            // case it comes back with the next list.
            if s.in_flight.contains_key(&id) || s.done.iter().any(|d| d.0 == id) {
                continue;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            s.in_flight.insert(id, cancel.clone());
            let spare = s.spare.pop();
            return Some((id, cancel, spare));
        }
        if !wait {
            return None;
        }
        s = shared.wake.wait(s).ok()?;
    }
}

/// Hand in a tile that was taken, or nothing if it was given up.
fn give<T>(shared: &Shared<T>, id: NodeId, tile: Option<T>) {
    let Ok(mut s) = shared.state.lock() else {
        return;
    };
    s.in_flight.remove(&id);
    match tile {
        Some(t) => {
            shared.baked.fetch_add(1, Ordering::Relaxed);
            s.done.push((id, t));
        }
        None => {
            shared.cancelled.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Bake the most urgent tile. False if there was none.
fn bake_one<T: Send>(shared: &Shared<T>, bake: &Bake<T>, wait: bool) -> bool {
    let Some((id, cancel, spare)) = take(shared, wait) else {
        return false;
    };
    let start = Instant::now();
    let tile = bake(id, &cancel, spare);
    shared
        .busy_ns
        .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
    give(shared, id, tile);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn id(x: u32) -> NodeId {
        NodeId::new(5, x, 0)
    }
    fn wait_until(mut ready: impl FnMut() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Bakes that spin until released or cancelled, logging the order they started in.
    fn gated(workers: usize) -> (BakePool<u32>, Arc<AtomicBool>, Arc<Mutex<Vec<u32>>>) {
        let (gate, log) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Vec::new())),
        );
        let (g, l) = (gate.clone(), log.clone());
        let pool = BakePool::new(workers, move |id, cancel, _| {
            l.lock().unwrap().push(id.x);
            while !g.load(Ordering::Relaxed) {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Some(id.x)
        });
        (pool, gate, log)
    }

    #[test]
    fn upload_can_skip_a_busy_worker() {
        let pool = BakePool::new(1, |id, _, _| Some(id.x));
        wait_until(|| pool.try_publish(&[id(3)]));
        wait_until(|| !pool.shared.state.lock().unwrap().done.is_empty());
        let guard = pool.shared.state.lock().unwrap();
        let mut batch = vec![2];
        assert!(!pool.try_exchange(&mut batch, 1));
        assert_eq!(batch, [2]);
        assert!(!pool.try_publish(&[]));
        drop(guard);
        wait_until(|| pool.try_exchange(&mut batch, 1));
        assert_eq!(batch, [3]);
    }

    #[test]
    fn without_workers_the_caller_bakes() {
        let pool = BakePool::new(0, |id, _, _| Some(id.x));
        assert!(!pool.work());
        assert!(pool.try_publish(&[id(3), id(4)]));
        assert!(pool.work() && pool.work() && !pool.work());
        let mut batch = Vec::new();
        assert!(pool.try_exchange(&mut batch, 8));
        assert_eq!(batch, [3, 4]);

        // Or somebody else does.
        assert!(pool.try_publish(&[id(5)]));
        assert_eq!((pool.take(), pool.take()), (Some(id(5)), None));
        batch.clear();
        pool.give(id(5), Some(5));
        assert!(pool.try_exchange(&mut batch, 8));
        assert_eq!(batch, [5]);
    }

    #[test]
    fn workers_receive_uploaded_payloads_for_reuse() {
        let pool = BakePool::new(1, |id, _, spare| Some(spare.unwrap_or(0) + id.x));
        wait_until(|| pool.try_publish(&[id(3)]));
        wait_until(|| !pool.shared.state.lock().unwrap().done.is_empty());
        let mut batch = Vec::new();
        wait_until(|| pool.try_exchange(&mut batch, 1));
        assert_eq!(batch, [3]);
        wait_until(|| pool.try_exchange(&mut batch, 1));
        assert!(batch.is_empty());
        wait_until(|| pool.try_publish(&[id(5)]));
        wait_until(|| !pool.shared.state.lock().unwrap().done.is_empty());
        wait_until(|| pool.try_exchange(&mut batch, 1));
        assert_eq!(batch, [8]);
    }

    #[test]
    fn urgent_tiles_start_first_and_stale_ones_are_cancelled() {
        let (pool, gate, log) = gated(1);
        wait_until(|| pool.try_publish(&[id(1), id(2), id(3)]));
        wait_until(|| log.lock().unwrap().len() == 1);
        assert_eq!(*log.lock().unwrap(), [1]);

        // The camera turned: 1 and 2 are no longer wanted, 9 is most urgent.
        wait_until(|| pool.try_publish(&[id(9), id(3)]));
        wait_until(|| log.lock().unwrap().len() == 2);
        assert_eq!(*log.lock().unwrap(), [1, 9]);
        assert_eq!(pool.stats().cancelled, 1);

        gate.store(true, Ordering::Relaxed);
        let mut got = vec![];
        let mut batch = Vec::new();
        wait_until(|| {
            if pool.try_exchange(&mut batch, 8) {
                got.extend_from_slice(&batch);
            }
            got.len() == 2
        });
        assert_eq!(got, [9, 3]);
        assert_eq!(*log.lock().unwrap(), [1, 9, 3], "tile 2 must never start");
    }

    #[test]
    fn republishing_does_not_bake_twice() {
        let (pool, gate, log) = gated(3);
        let all: Vec<_> = (0..6).map(id).collect();
        for _ in 0..50 {
            pool.try_publish(&all);
        }
        gate.store(true, Ordering::Relaxed);
        wait_until(|| {
            pool.try_publish(&all);
            pool.shared.state.lock().unwrap().done.len() == 6
        });
        let mut started = log.lock().unwrap().clone();
        started.sort_unstable();
        assert_eq!(started, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_tile_wanted_again_after_cancellation_is_baked() {
        let (pool, gate, _) = gated(2);
        wait_until(|| pool.try_publish(&[id(4)]));
        wait_until(|| pool.shared.state.lock().unwrap().in_flight.len() == 1);
        wait_until(|| pool.try_publish(&[]));
        gate.store(true, Ordering::Relaxed);
        wait_until(|| {
            pool.try_publish(&[id(4)]);
            !pool.shared.state.lock().unwrap().done.is_empty()
        });
        let mut batch = Vec::new();
        wait_until(|| pool.try_exchange(&mut batch, 8));
        assert_eq!(batch.len(), 1);
    }
}
