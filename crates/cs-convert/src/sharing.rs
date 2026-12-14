//! CONV-050 (Q-1829): how a run shares the machine with other work. A [`Gate`] bounds how many threads of a pool
//! work at once, with a bound that may change while the pool runs; a cancel flag stops a run at its next batch.

use std::{
    cell::RefCell,
    fmt,
    num::NonZeroUsize,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

/// The threads this machine runs at once, at least 1.
pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, NonZeroUsize::get)
}

/// The most scan threads that work while a preview converts: two cores fewer than the machine has, at least 1.
pub fn limit_beside_preview(cores: usize) -> usize {
    cores.saturating_sub(2).max(1)
}

#[derive(Debug)]
struct GateState {
    limit: usize,
    busy: usize,
    /// The most threads busy at once since the last [`Gate::reset_peak`].
    peak: usize,
}

/// A bound on how many threads work at once. A thread works between [`Gate::enter`] and dropping its [`Permit`]; a
/// thread that would pass the bound waits. A thread that already holds a permit of the gate enters again at once
/// (work nested in a pool may run on a thread that holds one), so the bound counts threads, not entries.
pub struct Gate {
    state: Mutex<GateState>,
    freed: Condvar,
}

impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("Gate")
            .field("limit", &state.limit)
            .field("busy", &state.busy)
            .finish()
    }
}

thread_local! {
    /// The gates this thread holds a permit of, by address.
    static HELD: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

impl Gate {
    /// A gate letting `limit` threads work at once (at least 1).
    pub fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(GateState {
                limit: limit.max(1),
                busy: 0,
                peak: 0,
            }),
            freed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn address(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    /// Changes the bound (at least 1). Threads already working finish their step; new steps keep to the new bound.
    pub fn set_limit(&self, limit: usize) {
        self.lock().limit = limit.max(1);
        self.freed.notify_all();
    }

    pub fn limit(&self) -> usize {
        self.lock().limit
    }

    /// The threads working now.
    pub fn busy(&self) -> usize {
        self.lock().busy
    }

    /// The most threads that worked at once since the last reset.
    pub fn peak(&self) -> usize {
        self.lock().peak
    }

    pub fn reset_peak(&self) {
        let mut state = self.lock();
        state.peak = state.busy;
    }

    /// Waits until this thread may work, and counts it as working until the permit drops.
    pub fn enter(&self) -> Permit<'_> {
        let address = self.address();
        if HELD.with(|held| held.borrow().contains(&address)) {
            return Permit { gate: None };
        }
        let mut state = self.lock();
        while state.busy >= state.limit {
            state = self
                .freed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.busy += 1;
        state.peak = state.peak.max(state.busy);
        drop(state);
        HELD.with(|held| held.borrow_mut().push(address));
        Permit { gate: Some(self) }
    }
}

/// A thread's leave to work, from [`Gate::enter`].
#[must_use]
pub struct Permit<'a> {
    gate: Option<&'a Gate>,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let Some(gate) = self.gate else {
            return;
        };
        let address = gate.address();
        HELD.with(|held| held.borrow_mut().retain(|&other| other != address));
        gate.lock().busy -= 1;
        gate.freed.notify_all();
    }
}

/// How a run shares the machine: the gate its pool's steps pass, and the flag that cancels it.
#[derive(Clone, Debug, Default)]
pub struct Sharing {
    pub gate: Option<Arc<Gate>>,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Sharing {
    /// Waits for the gate, if any; work while the result is held.
    pub fn enter(&self) -> Option<Permit<'_>> {
        self.gate.as_deref().map(Gate::enter)
    }

    pub fn cancelled(&self) -> bool {
        self.cancel
            .as_deref()
            .is_some_and(|cancel| cancel.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        thread,
        time::Duration,
    };

    use rayon::prelude::*;

    use super::*;

    // CONV-050 (Q-1829): the scan pool's rule. Beside a preview it keeps two cores free, but never stops.
    #[test]
    fn conv_050_beside_a_preview_the_scan_keeps_two_cores_free_and_at_least_one_thread() {
        assert_eq!(limit_beside_preview(32), 30);
        assert_eq!(limit_beside_preview(4), 2);
        assert_eq!(limit_beside_preview(3), 1);
        assert_eq!(limit_beside_preview(2), 1);
        assert_eq!(limit_beside_preview(1), 1);
        assert!(cores() >= 1);
    }

    // CONV-050: a pool of eight threads passing a gate of three never has more than three at work, and a lowered
    // bound holds for the steps that start after it.
    #[test]
    fn conv_050_a_gated_pool_keeps_to_its_bound() {
        let gate = Arc::new(Gate::new(3));
        let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build().unwrap();
        let working = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        let step = |_: &usize| {
            let _permit = gate.enter();
            let now = working.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(2));
            working.fetch_sub(1, Ordering::SeqCst);
        };
        let items: Vec<usize> = (0..64).collect();
        pool.install(|| items.par_iter().for_each(step));
        assert_eq!(most.load(Ordering::SeqCst), 3);
        assert_eq!(gate.peak(), 3);
        assert_eq!(gate.busy(), 0);

        gate.set_limit(1);
        gate.reset_peak();
        most.store(0, Ordering::SeqCst);
        pool.install(|| items.par_iter().for_each(step));
        assert_eq!(most.load(Ordering::SeqCst), 1);
        assert_eq!(gate.peak(), 1);
    }

    // CONV-050: a thread holding a permit enters again without waiting (nested pool work), and a raised bound wakes
    // the threads waiting.
    #[test]
    fn conv_050_a_gate_is_reentrant_and_a_raised_bound_wakes_waiters() {
        let gate = Arc::new(Gate::new(1));
        let outer = gate.enter();
        let inner = gate.enter();
        assert_eq!(gate.busy(), 1);
        drop(inner);
        assert_eq!(gate.busy(), 1);
        let waiting = {
            let gate = Arc::clone(&gate);
            thread::spawn(move || {
                let _permit = gate.enter();
                gate.busy()
            })
        };
        thread::sleep(Duration::from_millis(20));
        assert!(!waiting.is_finished());
        gate.set_limit(2);
        assert_eq!(waiting.join().unwrap(), 2);
        drop(outer);
        assert_eq!(gate.busy(), 0);
    }

    #[test]
    fn conv_050_sharing_without_a_gate_or_flag_never_waits_nor_cancels() {
        let sharing = Sharing::default();
        assert!(sharing.enter().is_none());
        assert!(!sharing.cancelled());
        let flag = Arc::new(AtomicBool::new(false));
        let sharing = Sharing {
            gate: None,
            cancel: Some(Arc::clone(&flag)),
        };
        flag.store(true, Ordering::Relaxed);
        assert!(sharing.cancelled());
    }
}
