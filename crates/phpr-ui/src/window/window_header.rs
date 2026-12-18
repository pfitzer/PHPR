//! The window header: on Windows, and where a Linux compositor draws no title bar (GNOME on
//! Wayland), the menu bar doubles as the title bar with the window controls, like PhpStorm's.
//!
//! On Windows the buttons and the drag area are only declared; the system handles the clicks,
//! moving, snap layouts and the window menu. On Linux PHPR handles them itself, and frame,
//! shadow and edge resizing come from the widget library's window border.

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, Context, Decorations, Div, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Stateful, StatefulInteractiveElement, Styled,
    Window, WindowButton, WindowButtonLayout, WindowControlArea, WindowControls, div,
    prelude::FluentBuilder as _, px, rgb,
};

use super::{MainWindow, color};
use crate::icons::{SMALL_ICON_SIZE, icon};

/// How a platform treats window decorations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    Windows,
    /// Linux and FreeBSD: the compositor decides who decorates.
    Unix,
    /// The native title bar stays.
    Other,
}

impl Platform {
    const fn current() -> Platform {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(any(target_os = "linux", target_os = "freebsd")) {
            Platform::Unix
        } else {
            Platform::Other
        }
    }
}

/// Whether the menu bar has to serve as the title bar.
fn needs_header(platform: Platform, decorations: Decorations, fullscreen: bool) -> bool {
    match platform {
        Platform::Windows => !fullscreen,
        Platform::Unix => matches!(decorations, Decorations::Client { .. }),
        Platform::Other => false,
    }
}

/// The background of the project's letter tile.
const PROJECT_TILE: u32 = 0x0035_74F0;

/// `Project – file`, or `PHPR` while there is neither.
pub(super) fn title_text(project: Option<&str>, file: Option<&str>) -> String {
    match (project, file) {
        (Some(project), Some(file)) => format!("{project} \u{2013} {file}"),
        (Some(project), None) => project.to_owned(),
        (None, Some(file)) => file.to_owned(),
        (None, None) => "PHPR".to_owned(),
    }
}

/// The buttons to draw on the left and right side of the header.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct HeaderButtons {
    pub(super) left: Vec<WindowButton>,
    pub(super) right: Vec<WindowButton>,
}

/// The desktop's button layout, reduced to what the window manager supports.
fn header_buttons(layout: WindowButtonLayout, supported: WindowControls) -> HeaderButtons {
    let side = |buttons: &[Option<WindowButton>]| {
        buttons
            .iter()
            .flatten()
            .copied()
            .filter(|button| match button {
                WindowButton::Minimize => supported.minimize,
                WindowButton::Maximize => supported.maximize,
                WindowButton::Close => true,
            })
            .collect()
    };
    HeaderButtons {
        left: side(&layout.left),
        right: side(&layout.right),
    }
}

/// Minimize, maximize and close on the right, for desktops that report no layout.
fn default_layout() -> WindowButtonLayout {
    let mut right = WindowButtonLayout {
        left: Default::default(),
        right: Default::default(),
    };
    right.right = [
        Some(WindowButton::Minimize),
        Some(WindowButton::Maximize),
        Some(WindowButton::Close),
    ];
    right
}

impl MainWindow {
    /// Whether PHPR has to draw the window controls itself.
    pub(super) fn draws_window_header(&self, window: &Window) -> bool {
        #[cfg(test)]
        if self.client_decorations_for_test {
            return true;
        }
        // Tests run on a platform without hit testing, so only the override applies there.
        if cfg!(test) {
            return false;
        }
        needs_header(
            Platform::current(),
            window.window_decorations(),
            window.is_fullscreen(),
        )
    }

    /// The menu bar, with window controls and a draggable area under client-side decorations.
    pub(super) fn window_header(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.draws_window_header(window) {
            let widget = self.run_widget(cx);
            return self
                .menu_bar(Vec::new(), cx)
                .children(self.project_widgets(cx))
                .child(div().flex_1().h_full())
                .children(widget)
                .into_any_element();
        }
        let layout = cx.button_layout().unwrap_or_else(default_layout);
        let buttons = header_buttons(layout, window.window_controls());
        let maximized = window.is_maximized();
        let left: Vec<_> = buttons
            .left
            .into_iter()
            .map(|button| self.window_button(button, maximized, cx))
            .collect();
        let count = buttons.right.len();
        let right: Vec<_> = buttons
            .right
            .into_iter()
            .map(|button| self.window_button(button, maximized, cx))
            .collect();
        // The empty space after the menus moves the window.
        let drag_area = div().id("window-drag-area").flex_1().min_w_0().h_full();
        let drag_area = if cfg!(target_os = "windows") {
            drag_area.window_control_area(WindowControlArea::Drag)
        } else {
            drag_area
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, _cx| {
                        if event.click_count == 2 {
                            this.move_pending = false;
                            window.zoom_window();
                        } else {
                            this.move_pending = true;
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.move_pending = false),
                )
                .on_mouse_down_out(cx.listener(|this, _, _, _| this.move_pending = false))
                // The move starts with the first motion, so that a double click still arrives.
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _cx| {
                    if std::mem::take(&mut this.move_pending)
                        && event.pressed_button == Some(MouseButton::Left)
                    {
                        window.start_window_move();
                    }
                }))
                .on_mouse_down(MouseButton::Right, |event: &MouseDownEvent, window, _cx| {
                    window.show_window_menu(event.position);
                })
        };
        // The buttons lie over the right end of the bar instead of following the menus, so that
        // they stay in the window however wide the menus are drawn.
        let controls = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .flex()
            .items_center()
            // Window buttons of Windows sit flush with the right edge.
            .when(!cfg!(target_os = "windows"), |group| group.pr(px(8.0)))
            .bg(color(self.theme.ui.menu_bar_background))
            .occlude()
            .children(right);
        // Keeps the drag area clear of the buttons while there is room.
        let width = if cfg!(target_os = "windows") {
            46.0
        } else {
            32.0
        };
        let reserved = div().flex_none().w(px(width * count as f32));
        let widget = self.run_widget(cx);
        self.menu_bar(left, cx)
            .relative()
            .children(self.project_widgets(cx))
            .child(drag_area)
            .children(widget)
            .child(reserved)
            .child(controls)
            .into_any_element()
    }

    /// The project widget and the branch widget after the menus, as in PhpStorm's header.
    fn project_widgets(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut widgets = Vec::new();
        let Some(name) = self.project_view.read(cx).project_name() else {
            return widgets;
        };
        let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
        let tile = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.0))
            .rounded(px(5.0))
            .bg(rgb(PROJECT_TILE))
            .text_color(rgb(0x00FF_FFFF))
            .text_size(px(11.0))
            .child(letter);
        let widget = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .h(px(28.0))
                .px(px(8.0))
                .ml(px(8.0))
                .rounded(px(4.0))
                .hover(move |style| style.bg(hover))
        };
        let chevron = || {
            icon(
                IconName::ChevronDown,
                SMALL_ICON_SIZE,
                color(ui.menu_bar_foreground),
            )
        };
        widgets.push(
            widget("project-widget")
                .child(tile)
                .child(name.to_owned())
                .child(chevron())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_project_popup(window, cx);
                })),
        );
        if let Some(branch) = self.git.branch.clone() {
            // While its popup is shown the widget stays pressed.
            let open = self.branch_menu.is_some();
            let pressed = color(ui.pressed_background);
            widgets.push(
                widget("branch-widget")
                    .when(open, move |widget| widget.bg(pressed))
                    .child(icon(
                        IconName::GitBranch,
                        SMALL_ICON_SIZE,
                        color(ui.menu_bar_foreground),
                    ))
                    .child(branch)
                    .child(chevron())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_branch_menu(window, cx);
                    })),
            );
        }
        widgets
    }

    fn window_button(
        &self,
        button: WindowButton,
        maximized: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = &self.theme.ui;
        let (id, name) = match button {
            WindowButton::Minimize => ("window-minimize", IconName::Minus),
            WindowButton::Maximize if maximized => ("window-maximize", IconName::Copy),
            WindowButton::Maximize => ("window-maximize", IconName::Square),
            WindowButton::Close => ("window-close", IconName::X),
        };
        let windows = cfg!(target_os = "windows");
        let close = button == WindowButton::Close;
        // The close button of Windows turns red.
        let (hover, pressed) = if windows && close {
            (rgb(0x00C4_2B1C), rgb(0x00B2_2A1B))
        } else {
            (color(ui.hover_background), color(ui.pressed_background))
        };
        // The icon has its own color, so it follows the hover of its button as a group.
        let mut glyph = icon(name, SMALL_ICON_SIZE, color(ui.menu_bar_foreground));
        if windows && close {
            glyph = glyph.group_hover(id, |style| style.text_color(rgb(0x00FF_FFFF)));
        }
        let control = div()
            .id(id)
            .group(id)
            .debug_selector(move || id.to_owned())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .child(glyph);
        if windows {
            // Full height and flush with the corner; a close click arrives as the system's.
            let area = match button {
                WindowButton::Minimize => WindowControlArea::Min,
                WindowButton::Maximize => WindowControlArea::Max,
                WindowButton::Close => WindowControlArea::Close,
            };
            return control
                .w(px(46.0))
                .h_full()
                .occlude()
                .window_control_area(area);
        }
        control
            .size(px(28.0))
            .mx(px(2.0))
            .rounded(px(4.0))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| match button {
                WindowButton::Minimize => window.minimize_window(),
                WindowButton::Maximize => window.zoom_window(),
                WindowButton::Close => {
                    this.shut_down(window, cx);
                    window.remove_window();
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supported(minimize: bool, maximize: bool) -> WindowControls {
        WindowControls {
            minimize,
            maximize,
            ..WindowControls::default()
        }
    }

    #[test]
    fn only_a_missing_native_title_bar_needs_the_header() {
        let server = Decorations::Server;
        let client = Decorations::Client {
            tiling: Default::default(),
        };
        assert!(!needs_header(Platform::Unix, server, false));
        assert!(needs_header(Platform::Unix, client, false));
        assert!(needs_header(Platform::Windows, server, false));
        assert!(!needs_header(Platform::Windows, server, true));
        assert!(!needs_header(Platform::Other, client, false));
    }

    #[test]
    fn the_title_names_project_and_file() {
        assert_eq!(
            title_text(Some("shop"), Some("a.php")),
            "shop \u{2013} a.php"
        );
        assert_eq!(title_text(Some("shop"), None), "shop");
        assert_eq!(title_text(None, Some("a.php")), "a.php");
        assert_eq!(title_text(None, None), "PHPR");
    }

    #[test]
    fn the_default_layout_puts_all_buttons_on_the_right() {
        let buttons = header_buttons(default_layout(), supported(true, true));
        assert!(buttons.left.is_empty());
        assert_eq!(
            buttons.right,
            [
                WindowButton::Minimize,
                WindowButton::Maximize,
                WindowButton::Close
            ]
        );
    }

    #[test]
    fn unsupported_buttons_are_left_out_but_close_stays() {
        let buttons = header_buttons(default_layout(), supported(false, false));
        assert_eq!(buttons.right, [WindowButton::Close]);
    }

    #[test]
    fn the_side_chosen_by_the_desktop_is_kept() {
        let mut layout = default_layout();
        std::mem::swap(&mut layout.left, &mut layout.right);
        let buttons = header_buttons(layout, supported(true, true));
        assert_eq!(buttons.left.len(), 3);
        assert!(buttons.right.is_empty());
    }
}
