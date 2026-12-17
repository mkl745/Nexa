//! Channels: bounded/unbounded MPSC and oneshot.
//!
//! The bounded channel is the backpressure primitive of the runtime: `send`
//! parks while the queue is full, `try_send` reports `Full`, and closing drops
//! queued values. Ordering is FIFO per sender and globally FIFO for a single
//! sender.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use crate::wakers::{WakerList, lock};

/// Send-side error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError<T> {
    /// The receiver is gone.
    Closed(T),
    /// The queue is full (only from `try_send`).
    Full(T),
}

impl<T> fmt::Display for SendError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::Closed(_) => f.write_str("channel closed"),
            SendError::Full(_) => f.write_str("channel full"),
        }
    }
}

impl<T: fmt::Debug> std::error::Error for SendError<T> {}

/// Receive-side error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvError {
    /// Every sender was dropped and the queue is drained.
    Closed,
    /// The deadline passed before a value arrived.
    Timeout,
}

impl fmt::Display for RecvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecvError::Closed => f.write_str("channel closed"),
            RecvError::Timeout => f.write_str("receive timed out"),
        }
    }
}

impl std::error::Error for RecvError {}

struct ChanState<T> {
    queue: VecDeque<Option<T>>,
    senders: usize,
    receiver_alive: bool,
}

struct ChanShared<T> {
    state: StdMutex<ChanState<T>>,
    capacity: Option<usize>,
    recv_wakers: WakerList,
    send_wakers: WakerList,
    closed: AtomicBool,
    dropped: AtomicUsize,
}

/// Multi-producer, single-consumer sender.
pub struct Sender<T> {
    shared: Arc<ChanShared<T>>,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        {
            let mut state = lock(&self.shared.state);
            state.senders += 1;
        }
        Sender {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T> fmt::Debug for Sender<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sender")
            .field("capacity", &self.shared.capacity)
            .finish()
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let wake = {
            let mut state = lock(&self.shared.state);
            state.senders = state.senders.saturating_sub(1);
            if state.senders == 0 {
                self.shared.closed.store(true, Ordering::Release);
                true
            } else {
                false
            }
        };
        if wake {
            self.shared.recv_wakers.wake_all();
            self.shared.send_wakers.wake_all();
        }
    }
}

impl<T> Sender<T> {
    /// Channel capacity (`None` = unbounded).
    pub fn capacity(&self) -> Option<usize> {
        self.shared.capacity
    }

    /// True once the receiver dropped.
    pub fn is_closed(&self) -> bool {
        !lock(&self.shared.state).receiver_alive
    }

    /// Queues `value`, parking while the bounded queue is full.
    pub fn send(&self, value: T) -> SendFuture<'_, T> {
        SendFuture {
            sender: self,
            value: Some(value),
            edge: None,
        }
    }

    /// Queues `value` without waiting.
    pub fn try_send(&self, value: T) -> Result<(), SendError<T>> {
        let mut state = lock(&self.shared.state);
        if !state.receiver_alive {
            return Err(SendError::Closed(value));
        }
        if let Some(cap) = self.shared.capacity
            && state.queue.len() >= cap
        {
            return Err(SendError::Full(value));
        }
        state.queue.push_back(Some(value));
        drop(state);
        self.shared.recv_wakers.wake_one();
        Ok(())
    }

    /// Blocking send for non-async callers (HTTP accept loops, FFI callbacks).
    ///
    /// Parks the OS thread; never call this from a task running on a worker
    /// thread — use [`Sender::send`] there.
    pub fn send_blocking(&self, value: T) -> Result<(), SendError<T>> {
        let mut value = value;
        loop {
            match self.try_send(value) {
                Ok(()) => return Ok(()),
                Err(SendError::Closed(v)) => return Err(SendError::Closed(v)),
                Err(SendError::Full(v)) => {
                    value = v;
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
        }
    }
}

/// Future returned by [`Sender::send`].
#[derive(Debug)]
pub struct SendFuture<'a, T> {
    sender: &'a Sender<T>,
    value: Option<T>,
    edge: Option<crate::deadlock::WaitEdge>,
}

impl<T> Unpin for SendFuture<'_, T> {}

impl<T> Future for SendFuture<'_, T> {
    type Output = Result<(), SendError<T>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let mut state = lock(&this.sender.shared.state);
        if !state.receiver_alive {
            let value = this.value.take().expect("value present");
            return Poll::Ready(Err(SendError::Closed(value)));
        }
        let full = this
            .sender
            .shared
            .capacity
            .is_some_and(|cap| state.queue.len() >= cap);
        if !full {
            let value = this.value.take().expect("value present");
            state.queue.push_back(Some(value));
            drop(state);
            this.edge = None;
            this.sender.shared.recv_wakers.wake_one();
            return Poll::Ready(Ok(()));
        }
        drop(state);
        this.sender.shared.send_wakers.register(cx.waker());
        Poll::Pending
    }
}

/// Receiving half.
pub struct Receiver<T> {
    shared: Arc<ChanShared<T>>,
}

impl<T> fmt::Debug for Receiver<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Receiver")
            .field("capacity", &self.shared.capacity)
            .finish()
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        {
            let mut state = lock(&self.shared.state);
            state.receiver_alive = false;
            // Dropping queued values releases their resources now rather than
            // at sender-drop time.
            self.shared
                .dropped
                .fetch_add(state.queue.len(), Ordering::Relaxed);
            state.queue.clear();
        }
        self.shared.closed.store(true, Ordering::Release);
        self.shared.send_wakers.wake_all();
    }
}

impl<T> Receiver<T> {
    /// Waits for the next value.
    pub fn recv(&self) -> RecvFuture<'_, T> {
        RecvFuture { receiver: self }
    }

    /// Takes the next value if one is queued.
    pub fn try_recv(&self) -> Result<T, RecvError> {
        let mut state = lock(&self.shared.state);
        match state.queue.pop_front() {
            Some(Some(value)) => {
                drop(state);
                self.shared.send_wakers.wake_all();
                Ok(value)
            }
            Some(None) => Err(RecvError::Closed),
            None => {
                if state.senders == 0 {
                    Err(RecvError::Closed)
                } else {
                    Err(RecvError::Timeout)
                }
            }
        }
    }

    /// Blocking receive with a deadline; for non-async callers.
    pub fn recv_blocking(&self, timeout: Duration) -> Result<T, RecvError> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.try_recv() {
                Ok(value) => return Ok(value),
                Err(RecvError::Closed) => return Err(RecvError::Closed),
                Err(RecvError::Timeout) => {
                    if Instant::now() >= deadline {
                        return Err(RecvError::Timeout);
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
        }
    }

    /// Number of queued values.
    pub fn len(&self) -> usize {
        lock(&self.shared.state).queue.len()
    }

    /// True when the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Future returned by [`Receiver::recv`].
#[derive(Debug)]
pub struct RecvFuture<'a, T> {
    receiver: &'a Receiver<T>,
}

impl<T> Unpin for RecvFuture<'_, T> {}

impl<T> Future for RecvFuture<'_, T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut state = lock(&self.receiver.shared.state);
        if let Some(slot) = state.queue.pop_front() {
            drop(state);
            self.receiver.shared.send_wakers.wake_all();
            return Poll::Ready(slot);
        }
        if state.senders == 0 {
            return Poll::Ready(None);
        }
        self.receiver.shared.recv_wakers.register(cx.waker());
        Poll::Pending
    }
}

/// Creates a bounded channel. `capacity` must be > 0.
pub fn channel<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    assert!(capacity > 0, "bounded channel capacity must be > 0");
    build(Some(capacity))
}

/// Creates an unbounded channel. Backpressure is the caller's problem.
pub fn unbounded<T>() -> (Sender<T>, Receiver<T>) {
    build(None)
}

fn build<T>(capacity: Option<usize>) -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(ChanShared {
        state: StdMutex::new(ChanState {
            queue: VecDeque::new(),
            senders: 1,
            receiver_alive: true,
        }),
        capacity,
        recv_wakers: WakerList::new(),
        send_wakers: WakerList::new(),
        closed: AtomicBool::new(false),
        dropped: AtomicUsize::new(0),
    });
    (
        Sender {
            shared: Arc::clone(&shared),
        },
        Receiver { shared },
    )
}

// ---------------------------------------------------------------------------
// oneshot
// ---------------------------------------------------------------------------

struct OneState<T> {
    value: Option<T>,
    sender_alive: bool,
    waker: Option<Waker>,
}

/// Single-use sender.
pub struct OneShotSender<T> {
    state: Arc<StdMutex<OneState<T>>>,
}

impl<T> fmt::Debug for OneShotSender<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OneShotSender")
    }
}

impl<T> OneShotSender<T> {
    /// Delivers the value. Returns it back when the receiver is already gone.
    pub fn send(self, value: T) -> Result<(), T> {
        let waker = {
            let mut state = lock(&self.state);
            if !state.sender_alive || state.value.is_some() {
                return Err(value);
            }
            state.value = Some(value);
            state.sender_alive = false;
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }

    /// True when the receiver dropped before receiving.
    pub fn is_closed(&self) -> bool {
        !lock(&self.state).sender_alive
    }
}

impl<T> Drop for OneShotSender<T> {
    fn drop(&mut self) {
        let waker = {
            let mut state = lock(&self.state);
            state.sender_alive = false;
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// Single-use receiver.
pub struct OneShotReceiver<T> {
    state: Arc<StdMutex<OneState<T>>>,
}

impl<T> fmt::Debug for OneShotReceiver<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OneShotReceiver")
    }
}

impl<T> Future for OneShotReceiver<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut state = lock(&self.state);
        if let Some(value) = state.value.take() {
            return Poll::Ready(Some(value));
        }
        if !state.sender_alive {
            return Poll::Ready(None);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Creates a oneshot pair.
pub fn oneshot<T>() -> (OneShotSender<T>, OneShotReceiver<T>) {
    let state = Arc::new(StdMutex::new(OneState {
        value: None,
        sender_alive: true,
        waker: None,
    }));
    (
        OneShotSender {
            state: Arc::clone(&state),
        },
        OneShotReceiver { state },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_channel_reports_full() {
        let (tx, rx) = channel::<u32>(1);
        tx.try_send(1).expect("first fits");
        assert_eq!(tx.try_send(2).unwrap_err(), SendError::Full(2));
        assert_eq!(rx.try_recv().unwrap(), 1);
        assert_eq!(rx.try_recv().unwrap_err(), RecvError::Timeout);
        tx.try_send(3).expect("space again");
        assert_eq!(rx.try_recv().unwrap(), 3);
    }

    #[test]
    fn dropping_all_senders_closes_the_receiver() {
        let (tx, rx) = unbounded::<u8>();
        let tx2 = tx.clone();
        drop(tx);
        assert!(rx.try_recv().is_err());
        drop(tx2);
        assert_eq!(rx.try_recv().unwrap_err(), RecvError::Closed);
    }

    #[test]
    fn dropping_the_receiver_closes_the_sender() {
        let (tx, rx) = unbounded::<u8>();
        drop(rx);
        assert!(tx.is_closed());
        assert_eq!(tx.try_send(1).unwrap_err(), SendError::Closed(1));
    }

    #[test]
    fn oneshot_delivers_once() {
        let (tx, rx) = oneshot::<String>();
        tx.send("hello".to_string()).expect("delivered");
        let mut fut = std::pin::pin!(rx);
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(Some(value)) => assert_eq!(value, "hello"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn oneshot_reports_closed_when_sender_drops() {
        let (tx, rx) = oneshot::<u8>();
        drop(tx);
        let mut fut = std::pin::pin!(rx);
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);
        assert!(matches!(fut.as_mut().poll(&mut cx), Poll::Ready(None)));
    }

    #[derive(Default)]
    struct Flag(std::sync::atomic::AtomicUsize);

    impl std::task::Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}
