//! Cross-platform confirmations, hosted by the toolkit's modal and focus layers.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::component::{
    button::{Button, ButtonVariant, ButtonVariants},
    dialog::{Confirm, DialogEntrance, DialogFooter},
    Sizable, WindowExt,
};
use gpui_kit::{
    div, rems, App, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
};

// AlertDialog puts both strings in its fixed header. Keep plain text for the
// toolkit's automatic accessible name/description whenever it fits. A long path
// or diagnostic needs its own labeled viewport, not a clipped decision.
fn long_text(id: &'static str, role: Role, text: SharedString, height: f32) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .role(role)
        .aria_label(text.clone())
        .min_w_0()
        .max_h(rems(height))
        .overflow_y_scroll()
        .child(text)
}

/// Choice zero is always cancellation, including Escape and an unqualified Enter.
/// Close before answering so a continuation can safely open its own dialog.
pub(crate) fn ask(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    choices: &'static [(&'static str, ButtonVariant)],
    answer: impl FnOnce(usize, &mut Window, &mut App) + 'static,
) {
    let title = title.into();
    let detail = detail.into();
    let long_title = title.contains('\n') || title.chars().nth(96).is_some();
    let long_detail = detail.contains('\n') || detail.chars().nth(240).is_some();
    let answer = Rc::new(RefCell::new(Some(answer)));
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let roles = crate::theme::Roles::of(cx);
        let dialog = dialog
            .bg(roles.surface_raised)
            .border_color(roles.border_strong);
        let cancel = answer.clone();
        let dialog = if long_title {
            dialog.title(long_text(
                "confirmation-title",
                Role::Heading,
                title.clone(),
                6.,
            ))
        } else {
            dialog.title(title.clone())
        };
        let dialog = if long_detail {
            dialog.description(long_text(
                "confirmation-detail",
                Role::Label,
                detail.clone(),
                12.,
            ))
        } else {
            dialog.description(detail.clone())
        };
        dialog
            .centered()
            .entrance(DialogEntrance::None)
            .footer(
                DialogFooter::new()
                    .flex_wrap()
                    .children(
                        choices
                            .iter()
                            .enumerate()
                            .map(|(choice, (label, variant))| {
                                let answer = answer.clone();
                                let choose = Rc::new(move |window: &mut Window, cx: &mut App| {
                                    let answer = answer.borrow_mut().take();
                                    if let Some(answer) = answer {
                                        window.close_dialog(cx);
                                        answer(choice, window, cx);
                                    }
                                });
                                let click = choose.clone();
                                Button::new(("confirmation-choice", choice))
                                    .small()
                                    .label(*label)
                                    .with_variant(*variant)
                                    .on_click(move |_, window, cx| click(window, cx))
                                    // The dialog binds Enter to Confirm before GPUI's native
                                    // keyboard click. Let the focused choice answer it.
                                    .on_action(move |_: &Confirm, window, cx| choose(window, cx))
                            }),
                    ),
            )
            .on_close(move |_, window, cx| {
                let answer = cancel.borrow_mut().take();
                if let Some(answer) = answer {
                    answer(0, window, cx);
                }
            })
    });
}
