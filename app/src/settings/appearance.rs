//! The miniature workspace is painted from the draft. The native window
//! stays on its last saved material until Apply succeeds.
use super::*;
use crate::material::Material;
use gpui_kit::{component::Icon, linear_color_stop, linear_gradient, relative};

fn sample(material: Material, draft: AppearanceSettings, roles: Roles) -> Div {
    // Only the miniature's background is synthetic. The panels and each
    // content strip use the same opacity calculation as the live workspace.
    let pane = |opacity, ink, width| {
        div()
            .flex_1()
            .flex()
            .items_center()
            .px_2()
            .bg(material.work_surface(roles.content, opacity))
            .child(div().w(relative(width)).h(px(3.)).rounded_full().bg(ink))
    };
    div()
        .w_full()
        // The miniature is decorative, not text. Keep the preference rows reachable.
        .h(px(56.))
        .flex()
        .flex_col()
        .rounded(px(compact::CONTROL_RADIUS))
        .overflow_hidden()
        .bg(linear_gradient(
            115.,
            linear_color_stop(roles.accent, 0.),
            linear_color_stop(roles.status.removed, 1.),
        ))
        .child(
            div()
                .flex()
                .gap_1()
                .p_1()
                .bg(material.panel(&roles))
                .children(
                    [
                        roles.status.removed,
                        roles.status.warning,
                        roles.status.added,
                    ]
                    .map(|ink| div().size_1().rounded_full().bg(ink)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .child(
                    div()
                        .w(relative(0.30))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .p_2()
                        .bg(material.panel(&roles))
                        .children([1., 0.66, 1., 0.75, 1.].map(|width| {
                            div()
                                .w(relative(width))
                                .h(px(2.))
                                .rounded_full()
                                .bg(roles.text_muted.opacity(0.6))
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(pane(draft.terminal_opacity, roles.accent, 0.64))
                        .child(pane(draft.editor_opacity, roles.content_text, 0.84))
                        .child(pane(draft.diff_opacity, roles.status.added, 0.52)),
                ),
        )
}

fn mode_help(mode: PanelAppearance, system: Material) -> &'static str {
    match (mode, system) {
        (PanelAppearance::Graphite, _) => {
            "Graphite uses opaque panels and keeps your opacity settings."
        }
        (_, Material::Graphite) if !cfg!(target_os = "macos") => {
            "Using Graphite. Glass requires macOS."
        }
        (_, Material::Graphite) => "Using Graphite. System settings prevent background blur.",
        (PanelAppearance::Automatic, Material::Glass) => {
            "Automatic uses Glass on this Mac and respects Reduce Transparency."
        }
        (PanelAppearance::Glass, Material::Glass) => {
            "Glass uses macOS blur. Set each work area’s opacity below."
        }
    }
}

fn previews(
    draft: &SettingsDraft,
    system: Material,
    roles: Roles,
    cx: &mut Context<TerminalWindow>,
) -> AnyElement {
    let ids = ["preview-automatic", "preview-glass", "preview-graphite"];
    let appearance = draft.draft.appearance;
    let radius = gpui_kit::component::Theme::global(cx).radius_lg;
    div()
        .flex()
        .flex_none()
        .gap_3()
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
                .child(
                    div()
                        .relative()
                        .p_1()
                        .rounded(radius)
                        .border_1()
                        .border_color(if selected {
                            roles.accent
                        } else {
                            roles.border_strong
                        })
                        .when(selected, |tile| tile.bg(roles.row_rest(true)))
                        .child(sample(material, appearance, roles))
                        .when(selected, |tile| {
                            tile.child(
                                div()
                                    .absolute()
                                    .bottom_2()
                                    .right_2()
                                    .size_4()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(roles.accent)
                                    .child(
                                        Icon::new(IconName::Check)
                                            .size_3()
                                            .text_color(roles.surface_base),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .mt_1()
                        .flex()
                        .justify_center()
                        .text_size(px(compact::ROW_TEXT_PX))
                        .line_height(px(16.))
                        .text_color(if selected {
                            roles.text
                        } else {
                            roles.text_muted
                        })
                        .when(selected, |row| row.font_weight(FontWeight::SEMIBOLD))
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

pub(super) fn controls(
    draft: &SettingsDraft,
    system: Material,
    roles: Roles,
    cx: &mut Context<TerminalWindow>,
) -> AnyElement {
    let mode = draft.draft.appearance.mode;
    let help = mode_help(mode, system);
    let disabled = draft.saving || mode == PanelAppearance::Graphite;
    let choices = [
        ("settings-appearance", "Appearance", &draft.mode),
        ("settings-sidebar-view", "Sidebar view", &draft.sidebar_view),
        (
            "settings-open-items-layout",
            "Open items layout",
            &draft.open_items_layout,
        ),
    ];
    let opacities = [
        (
            "settings-terminal-opacity",
            "Terminal opacity",
            &draft.terminal_opacity,
        ),
        (
            "settings-editor-opacity",
            "Editor opacity",
            &draft.editor_opacity,
        ),
        ("settings-diff-opacity", "Diff opacity", &draft.diff_opacity),
    ];

    let picker_column = |(id, label, picker), disabled| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(px(compact::ROW_TEXT_PX))
            .line_height(px(16.))
            .text_color(roles.text)
            .child(label)
            .child(select_control(id, label, roles, picker, disabled))
    };

    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(6.))
        .pb(px(6.))
        .mb(px(4.))
        .border_b_1()
        .border_color(roles.border)
        .child(
            div()
                .flex()
                .gap_3()
                .children(choices.map(|choice| picker_column(choice, draft.saving))),
        )
        .child(previews(draft, system, roles, cx))
        .child(
            div()
                .id("settings-appearance-help")
                .test_support()
                .aria_label(help)
                .text_xs()
                .line_height(px(16.))
                .text_color(roles.text_muted)
                .child(help),
        )
        .child(
            div()
                .flex()
                .gap_3()
                .pt_2()
                .border_t_1()
                .border_color(roles.border)
                .children(opacities.map(|choice| picker_column(choice, disabled))),
        )
        .child(
            div()
                .id("settings-opacity-help")
                .test_support()
                .aria_label(OPACITY_HELP)
                .text_xs()
                .line_height(px(16.))
                .text_color(roles.text_muted)
                .child(OPACITY_HELP),
        )
        .into_any_element()
}
