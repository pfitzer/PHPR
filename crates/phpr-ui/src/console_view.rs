//! The `Console` tab of the Git tool window: the commands that were run and what they printed.

use std::time::{Duration, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    App, ClickEvent, ClipboardItem, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use jiff::{Timestamp, tz::TimeZone};
use phpr_vcs::{Console, ConsoleLine, LineKind};

use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::theme::Theme;
use crate::window::color;

/// How often the log is looked at.
const POLL: Duration = Duration::from_millis(100);

/// The text of a line as shown and copied: a command starts with its time of day.
fn shown(line: &ConsoleLine) -> String {
    match line.time {
        Some(time) => format!("{}: {}", clock(time), line.text),
        None => line.text.clone(),
    }
}

/// The local time of day, to the millisecond.
fn clock(time: SystemTime) -> String {
    Timestamp::try_from(time).map_or_else(
        |_| "--:--:--.---".to_owned(),
        |time| {
            let local = time.to_zoned_datetime(TimeZone::system());
            local.strftime("%H:%M:%S%.3f").to_string()
        },
    )
}

/// The content of the Git tool window.
pub(crate) struct ConsoleView {
    theme: Theme,
    focus: FocusHandle,
    console: Console,
    lines: Vec<ConsoleLine>,
    /// The revision `lines` was taken at.
    seen: u64,
    wrap: bool,
    /// The selected lines: where the selection started and where it ends.
    selected: Option<(usize, usize)>,
    scroll: ScrollHandle,
}

impl Focusable for ConsoleView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ConsoleView {
    pub(crate) fn new(theme: Theme, console: Console, cx: &mut Context<Self>) -> ConsoleView {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, ConsoleView::refresh).is_err() {
                    break;
                }
            }
        })
        .detach();
        ConsoleView {
            theme,
            focus: cx.focus_handle(),
            console,
            lines: Vec::new(),
            seen: 0,
            wrap: false,
            selected: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// Takes over new lines and follows them.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let revision = self.console.revision();
        if revision != self.seen {
            self.seen = revision;
            self.lines = self.console.lines();
            self.selected = None;
            self.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    /// The selected lines, or all without a selection.
    fn text(&self) -> String {
        let (from, to) = self.selected.map_or((0, usize::MAX), |(a, b)| {
            (a.min(b), a.max(b).saturating_add(1))
        });
        self.lines
            .iter()
            .take(to)
            .skip(from)
            .map(shown)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn tool(
        &self,
        id: &'static str,
        name: IconName,
        on: bool,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.0))
            .h(px(26.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .child(icon(name, SMALL_ICON_SIZE, color(ui.foreground)));
        if on {
            button = button.bg(color(ui.stripe_button_selected_background));
        }
        button
    }
}

impl Render for ConsoleView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let selected = color(editor.selection_background);
        let (normal, failed) = (color(editor.foreground), color(editor.console_error));
        let toolbar = div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .p(px(3.0))
            .border_r_1()
            .border_color(color(ui.border))
            .child(
                self.tool("console-wrap", IconName::TextWrap, self.wrap)
                    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.wrap = !this.wrap;
                        cx.notify();
                    })),
            )
            .child(
                self.tool("console-end", IconName::ArrowDownToLine, false)
                    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.scroll.scroll_to_bottom();
                        cx.notify();
                    })),
            )
            .child(
                self.tool("console-clear", IconName::Trash, false)
                    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.console.clear();
                        this.refresh(cx);
                    })),
            );
        let range = self.selected.map(|(a, b)| a.min(b)..=a.max(b));
        let wrap = self.wrap;
        let rows = self.lines.iter().enumerate().map(|(index, line)| {
            let mut row = div()
                .id(SharedString::from(format!("console-line-{index}")))
                .flex_none()
                .min_h(px(17.0))
                .px(px(8.0))
                .text_color(match line.kind {
                    LineKind::Error => failed,
                    LineKind::Command | LineKind::Output => normal,
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    let start = match this.selected {
                        Some((start, _)) if event.modifiers().shift => start,
                        _ => index,
                    };
                    this.selected = Some((start, index));
                    cx.notify();
                }))
                .child(SharedString::from(shown(line)));
            if !wrap {
                row = row.whitespace_nowrap();
            }
            if range.as_ref().is_some_and(|range| range.contains(&index)) {
                row = row.bg(selected);
            }
            row
        });
        let mut log = div()
            .id("console-log")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .py(px(4.0))
            .font_family("JetBrains Mono")
            .track_scroll(&self.scroll)
            .children(rows);
        log = if wrap {
            log.overflow_y_scroll()
        } else {
            log.overflow_scroll()
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_row()
            .bg(color(editor.background))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if !event.keystroke.modifiers.secondary(cx) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "c" => cx.write_to_clipboard(ClipboardItem::new_string(this.text())),
                    "a" if !this.lines.is_empty() => {
                        this.selected = Some((0, this.lines.len() - 1));
                        cx.notify();
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(toolbar)
            .child(log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_starts_with_the_time_of_day() {
        let text = clock(SystemTime::UNIX_EPOCH + Duration::from_millis(1_500));
        // The hour depends on the time zone of the machine.
        assert_eq!(text.len(), 12, "{text}");
        assert!(text.ends_with(":01.500"), "{text}");
    }
}
