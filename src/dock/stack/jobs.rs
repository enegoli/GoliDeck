//! A small, bounded set of worker threads for calls that can hang on a slow share.
//!
//! A new set of requests replaces the one that is still waiting, and what nobody wants
//! any more is told to stop. A folder that hangs keeps one thread, however often it is
//! asked for again. The threads end when there is nothing left to do.
//!
//! `at_once` threads work at the same time. Up to `limit` exist while some of them are
//! stuck in a call whose result nobody wants any more.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(crate) struct Request<K, J> {
    pub key: K,
    pub job: J,
    /// Run once more even if the same key is being worked on (its folder has changed).
    pub again: bool,
}

/// One request taken by a worker.
pub(crate) struct Task<K, J> {
    pub key: K,
    pub job: J,
    /// Set when the result is no longer wanted.
    pub stop: Arc<AtomicBool>,
}

struct Running<K, J> {
    key: K,
    stop: Arc<AtomicBool>,
    next: Option<J>,
}

struct State<K, J> {
    waiting: VecDeque<(K, J)>,
    running: Vec<Running<K, J>>,
    threads: usize,
    at_once: usize,
}

impl<K, J> State<K, J> {
    /// Tasks that were told to stop but have not ended yet.
    fn stopping(&self) -> usize {
        self.running.iter().filter(|r| r.stop.load(Ordering::SeqCst)).count()
    }
}

pub(crate) struct Queue<K, J>(Mutex<State<K, J>>);

impl<K: Clone + PartialEq, J: Clone> Queue<K, J> {
    fn lock(&self) -> MutexGuard<'_, State<K, J>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next request, or None: the calling thread has to end then.
    pub fn next(&self) -> Option<Task<K, J>> {
        let mut state = self.lock();
        // Another thread took the place of this one while it was stuck.
        let replaced = state.running.len() - state.stopping() >= state.at_once;
        let task = if replaced { None } else { state.waiting.pop_front() };
        let Some((key, job)) = task else {
            state.threads -= 1;
            return None;
        };
        let stop = Arc::new(AtomicBool::new(false));
        state.running.push(Running {
            key: key.clone(),
            stop: Arc::clone(&stop),
            next: None,
        });
        Some(Task { key, job, stop })
    }

    /// Ends a task. Returns the newest request its result answers and whether it is going
    /// to run once more, or None if nobody wants the result.
    pub fn finish(&self, task: Task<K, J>) -> Option<(K, J, bool)> {
        let mut state = self.lock();
        let i = state.running.iter().position(|r| Arc::ptr_eq(&r.stop, &task.stop))?;
        let running = state.running.swap_remove(i);
        let stopped = task.stop.load(Ordering::SeqCst);
        match running.next {
            Some(newer) => {
                state.waiting.push_front((task.key.clone(), newer.clone()));
                (!stopped).then_some((task.key, newer, true))
            }
            None => (!stopped).then_some((task.key, task.job, false)),
        }
    }
}

pub(crate) struct Lane<K, J> {
    queue: Arc<Queue<K, J>>,
    limit: usize,
    /// Body of a worker thread: takes tasks until there are none.
    work: fn(&Queue<K, J>),
}

impl<K, J> Lane<K, J>
where
    K: Clone + PartialEq + Send + 'static,
    J: Clone + Send + 'static,
{
    pub fn new(at_once: usize, limit: usize, work: fn(&Queue<K, J>)) -> Self {
        let state = State {
            waiting: VecDeque::new(),
            running: Vec::new(),
            threads: 0,
            at_once,
        };
        Self {
            queue: Arc::new(Queue(Mutex::new(state))),
            limit,
            work,
        }
    }

    /// Everything that is wanted now. Anything else is dropped or told to stop.
    pub fn request(&self, wanted: Vec<Request<K, J>>) {
        let mut state = self.queue.lock();
        for running in &mut state.running {
            if !wanted.iter().any(|w| w.key == running.key) {
                running.stop.store(true, Ordering::SeqCst);
                running.next = None;
            }
        }
        state.waiting.clear();
        for Request { key, job, again } in wanted {
            match state.running.iter_mut().find(|r| r.key == key) {
                // A stopped task has no usable result: it has to run again.
                Some(r) if again || r.stop.load(Ordering::SeqCst) => r.next = Some(job),
                Some(_) => {}
                None => state.waiting.push_back((key, job)),
            }
        }
        let stopping = state.stopping();
        let useful = state.at_once.min(state.running.len() - stopping + state.waiting.len());
        while state.threads < self.limit.min(stopping + useful) {
            state.threads += 1;
            let (queue, work) = (Arc::clone(&self.queue), self.work);
            let spawned = std::thread::Builder::new()
                .name("golideck-stack".into())
                .spawn(move || work(&queue));
            if let Err(e) = spawned {
                state.threads -= 1;
                crate::util::log(&format!("stack worker: {e}"));
                break;
            }
        }
    }

    #[cfg(test)]
    fn threads(&self) -> usize {
        self.queue.lock().threads
    }
}

impl<K, J> Drop for Lane<K, J> {
    fn drop(&mut self) {
        let mut state = self.queue.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.waiting.clear();
        for running in &mut state.running {
            running.stop.store(true, Ordering::SeqCst);
            running.next = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::{Duration, Instant};

    use super::*;

    /// Reports the start of a run, waits until it may end, then reports the result.
    #[derive(Clone)]
    struct Job {
        id: usize,
        started: Sender<usize>,
        gate: Arc<AtomicBool>,
        results: Sender<(&'static str, usize)>,
    }

    static ACTIVE: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);

    fn work(queue: &Queue<&'static str, Job>) {
        while let Some(task) = queue.next() {
            PEAK.fetch_max(ACTIVE.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let _ = task.job.started.send(task.job.id);
            while !task.job.gate.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            ACTIVE.fetch_sub(1, Ordering::SeqCst);
            if let Some((key, job, _)) = queue.finish(task) {
                let _ = job.results.send((key, job.id));
            }
        }
    }

    fn next<T>(channel: &Receiver<T>) -> T {
        channel.recv_timeout(Duration::from_secs(10)).expect("a worker")
    }

    #[test]
    fn only_wanted_results_arrive_and_threads_stay_bounded() {
        check(1);
        check(2);
        assert!(PEAK.load(Ordering::SeqCst) <= 2);
    }

    fn check(at_once: usize) {
        let lane = Lane::new(at_once, 2, work);
        let (started, starts) = mpsc::channel();
        let (results, done) = mpsc::channel();
        let job = |id, gate: &Arc<AtomicBool>| Job {
            id,
            started: started.clone(),
            gate: Arc::clone(gate),
            results: results.clone(),
        };
        let one = |key, job, again| vec![Request { key, job, again }];
        let (hung, free) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));

        // Ordinary work takes no more threads than it should.
        let wait = Arc::new(AtomicBool::new(false));
        let four = |id, gate: &Arc<AtomicBool>| {
            let keys = ["a", "b", "c", "d"];
            Vec::from(keys.map(|key| Request { key, job: job(id, gate), again: false }))
        };
        lane.request(four(0, &wait));
        for _ in 0..at_once {
            assert_eq!(next(&starts), 0);
        }
        assert_eq!(lane.threads(), at_once);
        wait.store(true, Ordering::SeqCst);
        for _ in 0..4 {
            assert_eq!(next(&done).1, 0);
        }
        for _ in at_once..4 {
            assert_eq!(next(&starts), 0);
        }
        idle(&lane);

        // A share that hangs: asking again and again does not take more threads.
        lane.request(one("hung", job(1, &hung), false));
        assert_eq!(next(&starts), 1);
        for id in 2..500 {
            lane.request(one("hung", job(id, &hung), true));
        }
        assert_eq!(lane.threads(), 1);

        // Another folder is not held up by it, and its result is the only one.
        lane.request(one("local", job(500, &free), false));
        assert_eq!(next(&starts), 500);
        assert_eq!(next(&done), ("local", 500));

        // Back to the hung folder: its stopped run must not be mistaken for a result.
        lane.request(one("hung", job(501, &hung), false));
        hung.store(true, Ordering::SeqCst);
        assert_eq!(next(&starts), 501);
        assert_eq!(next(&done), ("hung", 501));

        // A change during a run: its result counts, and it runs once more.
        let slow = Arc::new(AtomicBool::new(false));
        lane.request(one("slow", job(600, &slow), false));
        assert_eq!(next(&starts), 600);
        for id in 601..610 {
            lane.request(one("slow", job(id, &slow), true));
        }
        slow.store(true, Ordering::SeqCst);
        assert_eq!(next(&starts), 609);
        assert_eq!([next(&done), next(&done)], [("slow", 609); 2]);

        // A burst keeps only the newest set.
        let block = Arc::new(AtomicBool::new(false));
        for id in 1000..1500 {
            lane.request(four(id, &block));
            assert!(lane.threads() <= 2);
        }
        block.store(true, Ordering::SeqCst);
        let mut keys: Vec<_> = (0..4).map(|_| next(&done).0).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["a", "b", "c", "d"]);

        idle(&lane);
        assert!(done.try_recv().is_err());
    }

    fn idle(lane: &Lane<&'static str, Job>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while lane.threads() > 0 {
            assert!(Instant::now() < deadline, "idle workers must end");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
