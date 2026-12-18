//! Short-lived messages raised by the window and drawn above its content.
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, Theme};
use gpui_kit::{
    div, px, AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
};

use crate::{
    app::TerminalWindow,
    theme::{compact, Roles},
};

const MAX_TOASTS: usize = 3;
const MESSAGE_LINE_HEIGHT: f32 = 18.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Error,
    Info,
}

impl Level {
    fn lifetime(self) -> Duration {
        match self {
            Self::Error => Duration::from_secs(6),
            Self::Info => Duration::from_secs(3),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Toast {
    id: u64,
    generation: u64,
    occurrences: u64,
    level: Level,
    message: String,
}

#[derive(Default)]
pub(crate) struct ToastStack {
    items: Vec<Toast>,
    next_id: u64,
}

impl ToastStack {
    /// Return a timer token only when a new expiration is needed.
    fn push(&mut self, message: String, level: Level) -> Option<(u64, u64)> {
        if level == Level::Error
            && let Some(error) = self
                .items
                .iter_mut()
                .find(|t| t.level == level && t.message == message)
        {
            error.occurrences += 1;
            return None;
        }
        if let Some(newest) = self.items.last_mut()
            && newest.message == message
            && newest.level == level
        {
            newest.generation += 1;
            return Some((newest.id, newest.generation));
        }

        self.next_id += 1;
        let toast = Toast {
            id: self.next_id,
            generation: 0,
            occurrences: 1,
            level,
            message,
        };
        let id = toast.id;
        self.items.push(toast);
        if self.items.len() > MAX_TOASTS {
            self.items.remove(0);
        }
        Some((id, 0))
    }

    #[cfg(test)]
    pub(crate) fn newest_id(&self) -> Option<u64> {
        self.items.last().map(|toast| toast.id)
    }

    #[cfg(test)]
    pub(crate) fn latest_error(&self) -> Option<&str> {
        self.items
            .iter()
            .rev()
            .find(|toast| toast.level == Level::Error)
            .map(|toast| toast.message.as_str())
    }

    #[cfg(test)]
    pub(crate) fn latest_info(&self) -> Option<&str> {
        self.items
            .iter()
            .rev()
            .find(|toast| toast.level == Level::Info)
            .map(|toast| toast.message.as_str())
    }

    fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|toast| toast.id != id);
        before != self.items.len()
    }

    fn expire(&mut self, id: u64, generation: u64) -> bool {
        if self
            .items
            .iter()
            .any(|toast| toast.id == id && toast.generation == generation)
        {
            self.dismiss(id)
        } else {
            false
        }
    }
}

impl TerminalWindow {
    pub(crate) fn push_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.push_toast(message.into(), Level::Error, cx);
    }

    pub(crate) fn push_info(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.push_toast(message.into(), Level::Info, cx);
    }

    fn push_toast(&mut self, message: String, level: Level, cx: &mut Context<Self>) {
        let Some((id, generation)) = self.interaction.toasts.push(message, level) else {
            cx.notify();
            return;
        };
        let lifetime = level.lifetime();
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(lifetime).await;
            let _ = weak.update(cx, |app, cx| {
                if app.interaction.toasts.expire(id, generation) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.interaction.toasts.dismiss(id) {
            cx.notify();
        }
    }

    pub(crate) fn toast_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.interaction.toasts.items.is_empty() {
            return None;
        }
        let roles = Roles::of(cx);
        let radius = Theme::global(cx).radius_lg;
        let weak = cx.weak_entity();
        Some(
            div()
                .id("toast-stack")
                .test_support()
                .absolute()
                .left_0()
                .right_0()
                .bottom_4()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .children(self.interaction.toasts.items.iter().map(|toast| {
                    let id = toast.id;
                    let message = SharedString::from(if toast.occurrences > 1 {
                        format!("{} ×{}", toast.message, toast.occurrences)
                    } else {
                        toast.message.clone()
                    });
                    let (role, icon, ink, dismiss_label) = match toast.level {
                        Level::Error => (
                            Role::Alert,
                            IconName::TriangleAlert,
                            roles.status.danger_text,
                            "Dismiss error",
                        ),
                        Level::Info => (
                            Role::Status,
                            IconName::Info,
                            roles.text_muted,
                            "Dismiss message",
                        ),
                    };
                    let dismiss = weak.clone();
                    div()
                        .id(format!("toast-{id}"))
                        .role(role)
                        .aria_label(message.clone())
                        .test_support()
                        .occlude()
                        .flex()
                        .items_center()
                        .gap(px(compact::INSET))
                        .w_full()
                        .max_w(px(420.))
                        .rounded(radius)
                        .px(px(compact::INSET))
                        .py_1()
                        .border_1()
                        .border_color(roles.border_strong)
                        .bg(roles.surface_raised)
                        .text_color(roles.text)
                        .text_size(px(compact::ROW_TEXT_PX))
                        .shadow_md()
                        .child(Icon::new(icon).size(px(compact::ICON)).text_color(ink))
                        // Scroll the message, never its dismiss button or the other notices.
                        .child(
                            div()
                                .id(format!("toast-message-{id}"))
                                .test_support()
                                .flex_1()
                                .min_w_0()
                                .line_height(px(MESSAGE_LINE_HEIGHT))
                                .max_h(px(3. * MESSAGE_LINE_HEIGHT))
                                .overflow_y_scroll()
                                .child(message),
                        )
                        .child(
                            Button::new(format!("dismiss-toast-{id}"))
                                .ghost()
                                .small()
                                .size(px(compact::CONTROL_HEIGHT))
                                .icon(IconName::X)
                                .accessibility_label(dismiss_label)
                                .on_click(move |event, window, cx| {
                                    if event.is_keyboard() {
                                        window.focus_prev(cx);
                                    }
                                    let _ = dismiss.update(cx, |app, cx| app.dismiss_toast(id, cx));
                                }),
                        )
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_errors_keep_the_original_expiration_even_with_an_intervening_message() {
        let mut stack = ToastStack::default();
        let (id, generation) = stack.push("error".into(), Level::Error).unwrap();
        assert_eq!(stack.push("error".into(), Level::Error), None);
        stack.push("other".into(), Level::Info);
        assert_eq!(stack.push("error".into(), Level::Error), None);
        assert_eq!(stack.items[0].occurrences, 3);
        assert!(stack.expire(id, generation));
        assert_eq!(stack.latest_error(), None);
        assert_eq!(stack.latest_info(), Some("other"));
    }

    #[test]
    fn a_stack_caps_at_three_and_restarts_the_newest_info_duplicate() {
        let mut stack = ToastStack::default();
        let first = stack.push("one".into(), Level::Error).unwrap();
        stack.push("two".into(), Level::Info);
        let third = stack.push("three".into(), Level::Info).unwrap();
        let restarted = stack.push("three".into(), Level::Info).unwrap();
        assert_eq!(restarted, (third.0, third.1 + 1));
        assert_eq!(stack.items.len(), 3);
        stack.push("four".into(), Level::Error);
        assert_eq!(
            stack
                .items
                .iter()
                .map(|toast| toast.message.as_str())
                .collect::<Vec<_>>(),
            ["two", "three", "four"]
        );
        assert!(!stack.expire(third.0, third.1));
        assert!(stack.expire(third.0, restarted.1));
        assert!(!stack.dismiss(first.0));
    }

    #[test]
    fn toast_levels_keep_legacy_lifetimes() {
        assert_eq!(Level::Error.lifetime(), Duration::from_secs(6));
        assert_eq!(Level::Info.lifetime(), Duration::from_secs(3));
    }
}
