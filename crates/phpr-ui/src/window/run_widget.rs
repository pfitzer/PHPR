//! The run widget in the header, as PhpStorm has it: the icon for listening to debug connections,
//! the selected run configuration as a drop-down, the buttons to run and to debug it (a stop
//! button while it runs).

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    ClickEvent, Context, Div, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use super::MainWindow;
use super::running::RunMode;
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::theme::Color;
use crate::window::color;

/// The green of the run and debug buttons.
const GREEN: Color = Color::rgb(0x0062_B543);

/// The red of the stop button.
const RED: Color = Color::rgb(0x00E0_5555);

/// What the selector shows when no configuration is selected: `Run` starts the current file.
pub(super) const CURRENT_FILE: &str = "Current File";

impl MainWindow {
    /// The name on the selector: the selected configuration, or `Current File`.
    pub(super) fn run_selector_label(&self, cx: &gpui_kit::gpui::App) -> String {
        let Some(root) = self.project_view.read(cx).project_root() else {
            return CURRENT_FILE.to_owned();
        };
        let all = self.session.run_configurations(&root.to_string_lossy());
        all.selected
            .filter(|name| all.configurations.iter().any(|c| &c.name == name))
            .unwrap_or_else(|| CURRENT_FILE.to_owned())
    }

    /// The widget; none without a project, as there is nothing to run.
    pub(super) fn run_widget(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.project_view.read(cx).project_root()?;
        let ui = &self.theme.ui;
        let running = self.run_view.read(cx).is_running();
        let listening = self.is_listening();
        let label = self.run_selector_label(cx);
        let hover = color(ui.hover_background);
        let button = |id: &'static str, name: IconName, tint: Color| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(28.0))
                .h(px(24.0))
                .rounded(px(4.0))
                .hover(move |style| style.bg(hover))
                .child(icon(name, SMALL_ICON_SIZE, color(tint)))
        };
        let listen = button(
            "run-widget-listen",
            IconName::Bug,
            if listening {
                GREEN
            } else {
                ui.menu_bar_foreground
            },
        )
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.toggle_listening(window, cx);
        }));
        let selector = div()
            .id("run-widget-selector")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .h(px(24.0))
            .px(px(8.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .text_color(color(ui.menu_bar_foreground))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_run_chooser(super::running::RunChoice::Select, window, cx);
            }))
            .child(SharedString::from(label))
            .child(icon(
                IconName::ChevronDown,
                SMALL_ICON_SIZE - 4.0,
                color(ui.menu_bar_foreground),
            ));
        let run = if running {
            button("run-widget-stop", IconName::Square, RED).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.stop_run(cx);
                },
            ))
        } else {
            button("run-widget-run", IconName::Play, GREEN).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.run_selected(RunMode::Run, window, cx);
                },
            ))
        };
        let debug = button("run-widget-debug", IconName::Bug, GREEN).on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                this.run_selected(RunMode::Debug, window, cx);
            },
        ));
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .flex_none()
                .mr(px(8.0))
                .child(listen)
                .child(selector)
                .child(run)
                .child(debug),
        )
    }
}
