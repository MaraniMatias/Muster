//! Drive asynchronous GPUI window creation on the headless test scheduler.

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use gpui_kit::{Task, TestAppContext};

/// Call after the App update that queued the open, so the task can borrow App.
pub(crate) fn finish<T: 'static>(cx: &TestAppContext, task: Task<T>) -> T {
    let mut task = pin!(task);
    cx.run_until_parked();
    match task.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("test window did not open before the scheduler parked"),
    }
}
