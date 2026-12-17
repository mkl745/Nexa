//! Async runtime behaviour: cancellation, failure isolation, deadlock
//! detection, timers, channels, blocking isolation and structured shutdown.

use std::future::pending;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use nexa_async::{
    AsyncConfig, AsyncRuntime, BlockingConfig, JoinError, Mutex, Notify, RecvError, Semaphore,
    channel, current_task, sleep, unbounded,
};
use nexa_runtime_core::{ResourceClass, ResourceLimits, ResourceRegistry};

fn rt(workers: usize) -> AsyncRuntime {
    AsyncRuntime::new(
        AsyncConfig::default()
            .with_workers(workers)
            .with_name("test"),
    )
    .expect("runtime")
}

#[test]
fn spawn_and_join_returns_the_value() {
    let rt = rt(2);
    let handle = rt.spawn(async { 21 * 2 }).unwrap();
    assert_eq!(rt.block_on(handle).unwrap(), 42);
    let report = rt.shutdown(Duration::from_millis(100));
    assert!(report.is_clean(), "{report:?}");
    assert_eq!(report.tasks_completed, 1);
}

#[test]
fn many_tasks_run_to_completion_on_all_workers() {
    let rt = rt(4);
    let handles: Vec<_> = (0..200u64)
        .map(|i| rt.spawn(async move { i * 2 }).unwrap())
        .collect();
    let sum: u64 = handles.into_iter().map(|h| rt.block_on(h).unwrap()).sum();
    assert_eq!(sum, (0..200u64).map(|i| i * 2).sum::<u64>());
    let stats = rt.stats();
    assert_eq!(stats.completed, 200);
    assert_eq!(stats.live, 0);
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn panicking_task_is_isolated_and_reported() {
    let rt = rt(2);
    let boom = rt.spawn(async { panic!("boom in task") }).unwrap();
    let err = rt.block_on(boom).unwrap_err();
    assert_eq!(err, JoinError::Panicked("boom in task".to_string()));
    assert_eq!(err.kind_str(), "panicked");

    // The runtime is still usable after a task panic.
    let ok = rt.spawn(async { 7 }).unwrap();
    assert_eq!(rt.block_on(ok).unwrap(), 7);
    // Counters are written by the finishing poll, which may land one tick
    // after the joiner observes the value (the completion is filled inside the
    // poll, the counters immediately after it). Wait instead of racing.
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.stats().completed < 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let stats = rt.stats();
    assert_eq!(stats.panicked, 1);
    assert_eq!(stats.completed, 1);
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn abort_cancels_a_running_task() {
    let rt = rt(2);
    let started = Arc::new(Notify::new());
    let bell = Arc::clone(&started);
    let handle = rt
        .spawn(async move {
            bell.notify_one();
            loop {
                sleep(Duration::from_millis(2)).await;
            }
        })
        .unwrap();
    rt.block_on(started.notified());
    handle.abort();
    assert!(handle.is_aborted());
    let err = rt.block_on(handle).unwrap_err();
    assert_eq!(err, JoinError::Cancelled);
    assert!(err.is_cancelled());
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn cancellation_token_is_observable_inside_a_task() {
    let rt = rt(2);
    // `signal` is a *separate* token from the task's own cancellation token:
    // cancelling a task's token would drop the future before it can return.
    let signal = rt.root_token().child();
    let observed = signal.clone();
    let handle = rt
        .spawn(async move {
            observed.cancelled().await;
            99
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    signal.cancel_with("test cancel");
    assert_eq!(rt.block_on(handle).unwrap(), 99);
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn timeout_reports_elapsed_without_cancelling_the_task() {
    let rt = rt(2);
    let handle = rt
        .spawn(async {
            sleep(Duration::from_millis(120)).await;
            5
        })
        .unwrap();
    let err = rt
        .block_on(rt.timeout(Duration::from_millis(20), handle))
        .unwrap_err();
    assert_eq!(err.to_string(), "deadline elapsed");

    let handle = rt
        .spawn(async {
            sleep(Duration::from_millis(30)).await;
            5
        })
        .unwrap();
    let joined = rt
        .block_on(rt.timeout(Duration::from_secs(2), handle))
        .expect("within deadline");
    assert_eq!(joined.unwrap(), 5);
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn sleep_respects_its_deadline() {
    let rt = rt(1);
    let start = Instant::now();
    rt.block_on(sleep(Duration::from_millis(40)));
    assert!(
        start.elapsed() >= Duration::from_millis(38),
        "woke early: {:?}",
        start.elapsed()
    );
    rt.shutdown(Duration::from_millis(50));
}

#[test]
fn bounded_channel_applies_backpressure() {
    let rt = rt(2);
    let (tx, rx) = channel::<u32>(1);
    let sent = Arc::new(StdMutex::new(Vec::new()));
    let writer_sent = Arc::clone(&sent);
    let writer = rt
        .spawn(async move {
            for value in 0..3u32 {
                tx.send(value).await.expect("send");
                writer_sent.lock().unwrap().push(value);
            }
            // Keep the sender alive until the reader has drained everything.
            tx
        })
        .unwrap();

    rt.block_on(sleep(Duration::from_millis(40)));
    // Capacity is 1: the writer must be parked on its second send.
    assert_eq!(
        *sent.lock().unwrap(),
        vec![0],
        "writer should be blocked by capacity 1"
    );

    let mut received = Vec::new();
    let reader = rt
        .spawn(async move {
            for _ in 0..3 {
                received.push(rx.recv().await.expect("value"));
            }
            received
        })
        .unwrap();
    assert_eq!(rt.block_on(reader).unwrap(), vec![0, 1, 2]);
    assert_eq!(*sent.lock().unwrap(), vec![0, 1, 2]);
    rt.block_on(writer).unwrap();
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn dropping_the_receiver_closes_the_channel_and_wakes_the_sender() {
    let rt = rt(2);
    let (tx, rx) = unbounded::<u8>();
    drop(rx);
    let handle = rt.spawn(async move { tx.send(1).await }).unwrap();
    let outcome = rt.block_on(handle).unwrap();
    assert!(matches!(outcome, Err(nexa_async::SendError::Closed(1))));
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn try_recv_distinguishes_empty_from_closed() {
    let (tx, rx) = unbounded::<u8>();
    assert_eq!(rx.try_recv().unwrap_err(), RecvError::Timeout);
    drop(tx);
    assert_eq!(rx.try_recv().unwrap_err(), RecvError::Closed);
}

#[test]
fn async_mutex_serializes_access() {
    let rt = rt(4);
    let mutex = Arc::new(Mutex::new(0u32));
    let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let mut handles = Vec::new();
    for _ in 0..50 {
        let mutex = Arc::clone(&mutex);
        let counter = Arc::clone(&counter);
        handles.push(
            rt.spawn(async move {
                let mut guard = mutex.lock().await.expect("lock");
                let current = *guard;
                // Yield to force interleaving attempts.
                sleep(Duration::from_micros(50)).await;
                *guard = current + 1;
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
            .unwrap(),
        );
    }
    for handle in handles {
        rt.block_on(handle).unwrap();
    }
    assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 50);
    assert_eq!(*mutex.try_lock().expect("free"), 50);
    rt.shutdown(Duration::from_millis(200));
}

#[test]
fn semaphore_bounds_concurrency() {
    let rt = rt(4);
    let sem = Arc::new(Semaphore::new(2));
    let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..10 {
        let sem = Arc::clone(&sem);
        let in_flight = Arc::clone(&in_flight);
        let peak = Arc::clone(&peak);
        handles.push(
            rt.spawn(async move {
                let _permit = sem.acquire().await.expect("permit");
                let now = in_flight.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                peak.fetch_max(now, std::sync::atomic::Ordering::SeqCst);
                sleep(Duration::from_millis(5)).await;
                in_flight.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            })
            .unwrap(),
        );
    }
    for handle in handles {
        rt.block_on(handle).unwrap();
    }
    assert!(
        peak.load(std::sync::atomic::Ordering::SeqCst) <= 2,
        "semaphore over-admitted"
    );
    assert_eq!(sem.available_permits(), 2);
    rt.shutdown(Duration::from_millis(200));
}

#[test]
fn self_deadlock_on_the_async_mutex_is_reported() {
    let rt = rt(2);
    let mutex = Arc::new(Mutex::new(0u8));
    let m = Arc::clone(&mutex);
    let handle = rt
        .spawn(async move {
            let _held = m.lock().await.expect("first lock");
            // Second lock from the same task cannot succeed.
            m.lock().await.expect_err("must not deadlock silently")
        })
        .unwrap();
    let report = rt.block_on(handle).unwrap();
    assert_eq!(report.what, "async mutex");
    assert!(report.path.contains("self"), "{report}");
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn join_cycle_is_detected_instead_of_hanging() {
    let rt = rt(2);
    let slot_a: Arc<StdMutex<Option<nexa_async::JoinHandle<()>>>> = Arc::new(StdMutex::new(None));
    let slot_b: Arc<StdMutex<Option<nexa_async::JoinHandle<()>>>> = Arc::new(StdMutex::new(None));
    let go_a = Arc::new(Notify::new());
    let go_b = Arc::new(Notify::new());
    let (tx, rx) = unbounded::<(char, bool)>();

    let (sa, ga, ta) = (Arc::clone(&slot_a), Arc::clone(&go_a), tx.clone());
    let a = rt
        .spawn(async move {
            ga.notified().await;
            let b = sa.lock().unwrap().take();
            // Note: `a` waits for `b`.
            if let Some(b) = b {
                let outcome = b.await;
                let _ = ta.send(('a', outcome.is_err())).await;
            }
        })
        .unwrap();
    let (sb, gb, tb) = (Arc::clone(&slot_b), Arc::clone(&go_b), tx.clone());
    let b = rt
        .spawn(async move {
            gb.notified().await;
            let other = sb.lock().unwrap().take();
            // `b` waits for `a`: with both edges registered this is a cycle.
            if let Some(other) = other {
                let outcome = other.await;
                let _ = tb.send(('b', outcome.is_err())).await;
            }
        })
        .unwrap();

    *slot_a.lock().unwrap() = Some(a);
    *slot_b.lock().unwrap() = Some(b);
    go_a.notify_one();
    go_b.notify_one();

    let mut outcomes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while outcomes.len() < 2 && Instant::now() < deadline {
        match rx.recv_blocking(Duration::from_millis(50)) {
            Ok(value) => outcomes.push(value),
            Err(RecvError::Timeout) => {}
            Err(RecvError::Closed) => break,
        }
    }
    assert_eq!(outcomes.len(), 2, "both joiners must finish: {outcomes:?}");
    assert!(
        outcomes.iter().any(|(_, err)| *err),
        "one side must observe the cycle: {outcomes:?}"
    );
    let report = rt.shutdown(Duration::from_millis(200));
    assert!(report.is_clean(), "{report:?}");
}

#[test]
fn blocking_pool_work_does_not_stall_timers_or_tasks() {
    let rt = rt(2);
    let started = Instant::now();
    let blocking = rt
        .spawn_blocking(|| {
            let thread = std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_string();
            std::thread::sleep(Duration::from_millis(150));
            thread
        })
        .unwrap();

    // A normal task must make progress while the blocking job is running.
    let quick = rt
        .spawn(async {
            sleep(Duration::from_millis(20)).await;
            1
        })
        .unwrap();
    assert_eq!(rt.block_on(quick).unwrap(), 1);
    assert!(
        started.elapsed() < Duration::from_millis(140),
        "worker was stalled by blocking work"
    );

    let thread_name = rt.block_on(blocking).unwrap();
    assert!(thread_name.contains("blocking"), "ran on {thread_name}");
    rt.shutdown(Duration::from_millis(200));
}

#[test]
fn blocking_pool_panics_become_join_errors() {
    let rt = rt(1);
    let handle = rt.spawn_blocking(|| panic!("blocking boom")).unwrap();
    let err = rt.block_on(handle).unwrap_err();
    assert_eq!(err, JoinError::Panicked("blocking boom".to_string()));
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn blocking_pool_backpressure_is_reported() {
    let config = AsyncConfig::default()
        .with_workers(1)
        .with_blocking(BlockingConfig {
            max_threads: 1,
            max_queued: 1,
            idle_timeout: Duration::from_secs(10),
        });
    // A short submit timeout so overload is reported instead of waiting for a
    // slot to free up mid-test.
    let rt = AsyncRuntime::new(config.with_submit_timeout(Duration::from_millis(20))).unwrap();
    let first = rt
        .spawn_blocking(|| std::thread::sleep(Duration::from_millis(300)))
        .unwrap();
    // Wait until the single thread has picked the job up, otherwise the second
    // job may simply take the free queue slot (a legitimate scheduling order).
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.stats().blocking.threads < 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let second = rt
        .spawn_blocking(|| std::thread::sleep(Duration::from_millis(300)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.stats().blocking.queued < 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        rt.stats().blocking.queued >= 1,
        "second job should be queued"
    );
    let err = rt.spawn_blocking(|| ()).unwrap_err();
    assert_eq!(err.kind(), nexa_runtime_core::ErrorKind::ResourceLimit);
    assert!(err.message().contains("blocking queue full"), "{err}");
    let _ = rt.block_on(first);
    let _ = rt.block_on(second);
    rt.shutdown(Duration::from_millis(300));
}

#[test]
fn scope_cancels_and_drains_its_members() {
    let rt = rt(2);
    let scope = rt.scope();
    for _ in 0..3 {
        scope.spawn(async { pending::<()>().await }).unwrap();
    }
    assert_eq!(scope.spawned(), 3);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(scope.live(), 3);

    let report = scope.shutdown(Duration::from_millis(100));
    assert_eq!(report.spawned, 3);
    assert!(report.is_clean(), "{report:?}");
    assert_eq!(scope.live(), 0);
    assert_eq!(rt.live_tasks(), 0);
    drop(scope);
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn dropping_a_scope_cancels_its_members() {
    let rt = rt(2);
    let before;
    {
        let scope = rt.scope();
        scope.spawn(async { pending::<()>().await }).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        before = rt.live_tasks();
        assert_eq!(before, 1);
    }
    // Drop is best-effort: it drops the futures immediately.
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.live_tasks() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(rt.live_tasks(), 0, "scope drop must not leak tasks");
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn shutdown_cancels_pending_tasks_and_reports_leaks_as_zero() {
    let rt = rt(2);
    for _ in 0..5 {
        rt.spawn(async { pending::<()>().await }).unwrap();
    }
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(rt.live_tasks(), 5);
    let report = rt.shutdown(Duration::from_millis(80));
    assert!(report.is_clean(), "{report:?}");
    assert_eq!(report.tasks_leaked, 0);
    // Cancelled or forced, but nothing may remain.
    assert_eq!(rt.live_tasks(), 0);
    // Idempotent.
    let again = rt.shutdown(Duration::from_millis(10));
    assert_eq!(again, report);
}

#[test]
fn shutdown_then_spawn_is_refused() {
    let rt = rt(1);
    rt.shutdown(Duration::from_millis(50));
    let err = rt.spawn(async {}).unwrap_err();
    assert_eq!(err.kind(), nexa_runtime_core::ErrorKind::Lifecycle);
}

#[test]
fn task_guards_are_released_so_the_ledger_returns_to_zero() {
    let ledger = ResourceRegistry::new(ResourceLimits::default().with_max_live(3)).into_shared();
    let rt = AsyncRuntime::new(
        AsyncConfig::default()
            .with_workers(2)
            .with_ledger(Arc::clone(&ledger)),
    )
    .unwrap();
    let mut handles = Vec::new();
    for _ in 0..3 {
        handles.push(rt.spawn(async { pending::<()>().await }).unwrap());
    }
    std::thread::sleep(Duration::from_millis(20));
    let err = rt.spawn(async {}).unwrap_err();
    assert_eq!(err.kind(), nexa_runtime_core::ErrorKind::ResourceLimit);
    assert_eq!(ledger.snapshot().class(ResourceClass::Task).live, 3);

    for handle in handles {
        handle.abort();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while ledger.snapshot().class(ResourceClass::Task).live > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(ledger.snapshot().class(ResourceClass::Task).live, 0);
    // Capacity is available again.
    let handle = rt.spawn(async { 1 }).unwrap();
    assert_eq!(rt.block_on(handle).unwrap(), 1);
    let report = rt.shutdown(Duration::from_millis(100));
    assert!(report.is_clean(), "{report:?}");
    assert!(
        ledger.is_clean(),
        "ledger must be empty after the last task finished"
    );
}

#[test]
fn current_task_is_visible_while_polling() {
    let rt = rt(1);
    let seen = rt.spawn(async { current_task() }).unwrap();
    let id = rt.block_on(seen).unwrap().expect("task id inside a task");
    assert_ne!(id.get(), 0, "task ids start at 1");
    rt.shutdown(Duration::from_millis(50));
}

#[test]
fn stats_record_polls_and_queue_shape() {
    let rt = rt(2);
    let handles: Vec<_> = (0..20)
        .map(|_| {
            rt.spawn(async { sleep(Duration::from_millis(1)).await })
                .unwrap()
        })
        .collect();
    for handle in handles {
        rt.block_on(handle).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.stats().completed < 20 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let stats = rt.stats();
    assert_eq!(stats.spawned, 20);
    assert_eq!(stats.completed, 20);
    assert!(
        stats.polls >= 20,
        "each task polls at least once: {stats:?}"
    );
    assert!(stats.queue_peak >= 1);
    assert_eq!(stats.live, 0);
    let rendered = stats.render();
    assert!(rendered.contains("spawned=20"), "{rendered}");
    rt.shutdown(Duration::from_millis(100));
}

#[test]
fn channel_values_are_dropped_when_the_receiver_goes_away() {
    #[derive(Debug)]
    struct Noisy(Arc<std::sync::atomic::AtomicUsize>);
    impl Drop for Noisy {
        fn drop(&mut self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let dropped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (tx, rx) = unbounded::<Noisy>();
    tx.try_send(Noisy(Arc::clone(&dropped))).unwrap();
    tx.try_send(Noisy(Arc::clone(&dropped))).unwrap();
    assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 0);
    drop(rx);
    assert_eq!(
        dropped.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "queued values must be dropped with the receiver"
    );
}
