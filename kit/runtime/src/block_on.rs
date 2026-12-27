// SPDX-License-Identifier: MIT
//! Waiting for a future where there is no async runtime.

use std::{
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
};

/// Wakes the thread that waits.
struct Signal {
    thread: Thread,
    woken: AtomicBool,
}

impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.woken.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

/// Runs `future` to its end on this thread, which sleeps while there is nothing to do.
///
/// For futures that need no runtime – a channel, a graphics adapter – and for threads that may wait: on a worker of an
/// async runtime it would keep the others waiting. What needs tokio's sockets or timers is waited for with
/// `tokio::runtime::Handle::block_on`.
///
/// ```
/// assert_eq!(kernoid_runtime::block_on(async { 6 * 7 }), 42);
/// ```
pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let signal = Arc::new(Signal { thread: thread::current(), woken: AtomicBool::new(false) });
    let waker = Waker::from(signal.clone());
    let mut context = Context::from_waker(&waker);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        // Anyone may unpark a thread, and it may wake by itself: only the signal counts.
        while !signal.woken.swap(false, Ordering::Acquire) {
            thread::park();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{future::poll_fn, sync::Mutex, time::Duration};

    use super::*;

    /// Ready once another thread has said so, which wakes whoever asked last.
    fn later(after: Duration) -> impl Future<Output = u32> {
        let shared: Arc<Mutex<(bool, Option<Waker>)>> = Arc::default();
        let other = shared.clone();
        thread::spawn(move || {
            thread::sleep(after);
            let mut shared = other.lock().unwrap();
            shared.0 = true;
            if let Some(waker) = shared.1.take() {
                waker.wake();
            }
        });
        let mut polls = 0;
        poll_fn(move |context| {
            polls += 1;
            let mut shared = shared.lock().unwrap();
            shared.1 = Some(context.waker().clone());
            if shared.0 { Poll::Ready(polls) } else { Poll::Pending }
        })
    }

    #[test]
    fn waits_for_another_thread_without_asking_again_and_again() {
        thread::current().unpark();
        assert!(block_on(later(Duration::from_millis(50))) <= 2);
        assert!(block_on(later(Duration::ZERO)) <= 2);
    }

    #[test]
    fn a_future_that_wakes_itself_goes_on() {
        let mut left = 1000;
        let counted = poll_fn(|context| {
            left -= 1;
            context.waker().wake_by_ref();
            if left == 0 { Poll::Ready("done") } else { Poll::Pending }
        });
        assert_eq!(block_on(counted), "done");
    }

    #[test]
    fn one_within_another() {
        let both = async {
            let inner = block_on(later(Duration::from_millis(20)));
            inner + later(Duration::from_millis(20)).await
        };
        assert!(block_on(both) <= 4);
    }
}
