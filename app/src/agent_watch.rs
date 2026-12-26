//! Follow idle shells across worktrees independently of Git refreshes.

use std::time::Duration;

use gpui_kit::Context;

use crate::app::TerminalWindow;

const FOLLOW_INTERVAL: Duration = Duration::from_secs(5);

impl TerminalWindow {
    pub(crate) fn start_follow_watch(&mut self, cx: &mut Context<Self>) {
        if self.terminals_state.follow_watch.is_some() {
            return;
        }
        self.terminals_state.follow_watch = Some(cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(FOLLOW_INTERVAL).await;
            if view.update(cx, |app, cx| app.run_follow_pass(cx)).is_err() {
                return;
            }
        }));
    }
}
