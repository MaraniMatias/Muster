//! The miniature workspace is painted from the draft. The native window
//! stays on its last saved material until Apply succeeds.
use super::*;
use crate::material::Material;
use gpui_kit::{component::Icon, linear_color_stop, linear_gradient, relative};

fn sample(material: Material, draft: AppearanceSettings, roles: Roles) -> Div {
    // Use a known backdrop, never the desktop. Paint each of the three
    // content strips independently so even a one-pane edit has a preview.
    let pane = |opacity, ink| {
        div()
            .flex_1()
            .flex()
            .items_center()
            .px_1()
            .bg(material.work_surface(roles.content, opacity))
            .child(div().w(relative(0.64)).h(px(2.)).rounded_full().bg(ink))
    };
    div()
        .w_full()
        .h(px(36.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(linear_gradient(
            115.,
            linear_color_stop(roles.accent, 0.),
            linear_color_stop(roles.status.removed, 1.),
        ))
        .child(div().h(px(6.)).bg(material.panel(&roles)))
        .child(
            div()
                .flex()
                .h(px(30.))
                .child(
                    div()
                        .w(relative(0.24))
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_1()
                        .bg(material.panel(&roles))
                        .children([true, false, true].map(|long| {
                            div()
                                .h(px(2.))
                                .rounded_full()
                                .bg(roles.text_muted.opacity(0.6))
                                .when(!long, |line| line.w(relative(0.66)))
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(pane(draft.terminal_opacity, roles.accent))
                        .child(pane(draft.editor_opacity, roles.content_text))
                        .child(pane(draft.diff_opacity, roles.status.added)),
                ),
        )
}

pub(super) fn previews(
    draft: &SettingsDraft,
    system: Material,
    roles: Roles,
    cx: &mut Context<TerminalWindow>,
) -> AnyElement {
    let ids = ["preview-automatic", "preview-glass", "preview-graphite"];
    let appearance = draft.draft.appearance;
    div()
        .flex()
        .flex_none()
        .gap_2()
        .mb_1()
        .children(MODES.into_iter().enumerate().map(|(index, mode)| {
            let selected = appearance.mode == mode;
            let material = match mode {
                PanelAppearance::Automatic => system,
                PanelAppearance::Glass => Material::Glass,
                PanelAppearance::Graphite => Material::Graphite,
            };
            let label = MODE_WORDS[index];
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .p(px(3.))
                .rounded(px(8.))
                .border_1()
                .border_color(if selected {
                    roles.accent
                } else {
                    roles.border_strong
                })
                .child(sample(material, appearance, roles))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(roles.text)
                        .when(selected, |row| {
                            row.child(Icon::new(IconName::Check).size_3().text_color(roles.accent))
                        })
                        .child(label),
                )
                .child(
                    Button::new(ids[index])
                        .text()
                        .absolute()
                        .inset_0()
                        .size_full()
                        .disabled(draft.saving)
                        .aria_selected(selected)
                        .accessibility_label(label)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            let Some(draft) =
                                app.dialogs.settings.as_ref().filter(|draft| !draft.saving)
                            else {
                                return;
                            };
                            draft.mode.update(cx, |picker, cx| {
                                picker.set_selected_index(
                                    Some(IndexPath::default().row(index)),
                                    window,
                                    cx,
                                );
                            });
                            app.edit_settings_draft(cx, |value| value.appearance.mode = mode);
                        })),
                )
        }))
        .into_any_element()
}
