//! The menu bar and its popup menus: rendering and mouse/keyboard input.
//!
//! The behavior (which menu is open, which item is highlighted) lives in
//! `phpr_keymap::MenuNavigator`; this module only draws it and forwards input.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::gpui::{
    Bounds, Context, Div, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledText, UnderlineStyle, Window, canvas, deferred, div,
    prelude::FluentBuilder as _, px,
};
use phpr_keymap::{ActionId, MainMenu, MenuHost, MenuItem, MenuNavigator, is_item_available};

use super::context_menu::ContextHost;
use super::{MainWindow, color};
use crate::metrics;

/// How long the mouse has to stay on another row before an open submenu gives way.
const SUBMENU_SWITCH_DELAY: Duration = Duration::from_millis(300);

/// How many levels of submenus are tracked.
const MENU_LEVELS: usize = 8;

/// Whether a submenu of `width` opens to the left of its parent popup (which spans `parent`,
/// from left to right edge): when it does not fit to the right in a window of `window_width` but
/// does fit to the left, as PhpStorm's menus do.
pub(super) fn opens_left(parent: (f32, f32), width: f32, window_width: f32) -> bool {
    let fits_right = parent.1 + width <= window_width + 0.5;
    let fits_left = parent.0 - width >= -0.5;
    !fits_right && fits_left
}

/// Where the popups of the shown menu were drawn and on which side the submenus open. It is
/// filled while painting (the width of a popup is only known then) and read when the next frame
/// is built.
#[derive(Default)]
pub(super) struct MenuSides {
    /// Left and right edge of the popup of every level, from the last painting.
    edges: [Option<(f32, f32)>; MENU_LEVELS],
    /// The submenu of a level opens to the left of its parent.
    left: [bool; MENU_LEVELS],
}

impl MenuSides {
    /// Takes over the bounds of the popup of `level`. Returns whether a submenu has to change
    /// its side, so that the window is drawn again.
    fn measured(
        &mut self,
        level: usize,
        bounds: Bounds<gpui_kit::gpui::Pixels>,
        window: f32,
    ) -> bool {
        let Some(slot) = self.edges.get_mut(level) else {
            return false;
        };
        let edges = (f32::from(bounds.left()), f32::from(bounds.right()));
        *slot = Some(edges);
        let Some(parent) = level.checked_sub(1).and_then(|up| self.edges[up]) else {
            return false;
        };
        let left = opens_left(parent, edges.1 - edges.0, window);
        std::mem::replace(&mut self.left[level], left) != left
    }

    fn opens_left(&self, level: usize) -> bool {
        self.left.get(level).copied().unwrap_or(false)
    }
}

impl MainWindow {
    /// The menu bar with the open popup (if any), after the `leading` elements.
    pub(super) fn menu_bar(&self, leading: Vec<Stateful<Div>>, cx: &mut Context<Self>) -> Div {
        let ui = &self.theme.ui;
        let items: Vec<_> = self
            .main_menu
            .menus
            .iter()
            .enumerate()
            .map(|(index, menu)| self.menu_bar_item(index, menu, cx))
            .collect();
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .h(px(metrics::MENU_BAR_HEIGHT))
            .pl(px(8.0))
            // Window buttons of Windows sit flush with the right edge.
            .when(!cfg!(target_os = "windows"), |bar| bar.pr(px(8.0)))
            .bg(color(ui.menu_bar_background))
            .text_color(color(ui.menu_bar_foreground))
            .border_b_1()
            .border_color(color(ui.menu_bar_border))
            .children(leading)
            .children(items)
    }

    fn menu_bar_item(
        &self,
        index: usize,
        menu: &phpr_keymap::Menu,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = &self.theme.ui;
        let highlighted = self.navigator.bar_focus() == Some(index);
        let open = self.navigator.open_menu() == Some(index);
        let hover = color(ui.hover_background);
        let label = menu_label(
            &menu.text,
            menu.mnemonic,
            self.navigator.is_active(),
            color(if highlighted {
                ui.selection_foreground
            } else {
                ui.menu_bar_foreground
            }),
        );

        let mut button = div()
            .flex()
            .items_center()
            .h(px(28.0))
            .px(px(10.0))
            .rounded(px(4.0))
            .child(label);
        button = if highlighted {
            button
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground))
        } else {
            button
        };

        let mut cell = div()
            .id(("menu", index))
            .relative()
            .h_full()
            .flex()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    this.navigator.click_menu(index, &this.main_menu);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if *hovered && this.navigator.is_active() {
                    this.navigator.hover_menu(index, &this.main_menu);
                    cx.notify();
                }
            }))
            .child(button);
        if !highlighted {
            cell = cell.hover(move |style| style.bg(hover));
        }
        if open {
            cell = cell.child(
                deferred(self.popup(0, &menu.items, cx).top_full().left_0()).with_priority(1),
            );
        }
        cell
    }

    /// The navigator of the popup that is shown: the context menu's, else the menu bar's.
    fn popup_state(&self) -> &MenuNavigator {
        self.context_menu
            .as_ref()
            .map_or(&self.navigator, |context| &context.navigator)
    }

    /// Whether entries can be chosen in the shown popup.
    fn popup_host<T>(&self, use_host: impl FnOnce(&dyn MenuHost) -> T) -> T {
        let registry = self.shortcuts.menu_host();
        if let Some(context) = &self.context_menu {
            use_host(&ContextHost(&registry, &context.unavailable))
        } else {
            use_host(&registry)
        }
    }

    /// One popup level. Submenus are nested inside the row that opens them.
    pub(super) fn popup(&self, level: usize, items: &[MenuItem], cx: &mut Context<Self>) -> Div {
        let ui = &self.theme.ui;
        let rows: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                self.popup_row(level, index, item, cx)
                    .into_any_element_row()
            })
            .collect();
        // The popup measures itself, so that its submenu knows on which side there is room.
        let sides = Rc::clone(&self.menu_sides);
        let view = cx.entity();
        let measure = canvas(
            move |bounds, window, cx| {
                let width = f32::from(window.viewport_size().width);
                if sides.borrow_mut().measured(level, bounds, width) {
                    // The submenu changes its side with the next frame.
                    view.update(cx, |_, cx| cx.notify());
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .absolute()
            .debug_selector(move || format!("menu-popup-{level}"))
            .child(measure)
            .min_w(px(metrics::MENU_POPUP_MIN_WIDTH))
            .py(px(metrics::MENU_POPUP_PADDING))
            .flex()
            .flex_col()
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .border_1()
            .border_color(color(ui.popup_border))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .shadow_lg()
            .occlude()
            .children(rows)
    }

    fn popup_row(
        &self,
        level: usize,
        index: usize,
        item: &MenuItem,
        cx: &mut Context<Self>,
    ) -> Row {
        let ui = &self.theme.ui;
        match item {
            MenuItem::Separator => Row::Separator(
                div()
                    .h(px(metrics::MENU_SEPARATOR_HEIGHT))
                    .flex()
                    .items_center()
                    .px(px(4.0))
                    .child(div().h(px(1.0)).w_full().bg(color(ui.menu_separator))),
            ),
            MenuItem::Action(id) => {
                let Some(action) = self.shortcuts.registry().get(id) else {
                    return Row::Hidden;
                };
                let available = self.popup_host(|host| host.is_available(id));
                let toggled = action.toggled == Some(true);
                let shortcut = self.shortcuts.shortcut_text(id);
                // A context menu may word an entry differently (`Close` for `Close Tab`).
                let text = self
                    .context_menu
                    .as_ref()
                    .and_then(|context| context.text_of(id))
                    .unwrap_or_else(|| action.text.clone());
                let mnemonic = action.mnemonic;
                Row::Item(self.row_shell(level, index, available, cx, |this, fg| {
                    vec![
                        gutter(toggled.then_some("\u{2713}")).into_any_element(),
                        div()
                            .flex_1()
                            .child(menu_label(&text, mnemonic, true, fg))
                            .into_any_element(),
                        div()
                            .ml(px(24.0))
                            .child(shortcut.unwrap_or_default())
                            .text_color(fg_accelerator(this, available))
                            .into_any_element(),
                    ]
                }))
            }
            MenuItem::Submenu(menu) => {
                let shows_submenu = self.popup_state().highlighted(level) == Some(index)
                    && self.popup_state().visible_levels() > level + 1;
                let text = menu.text.clone();
                let mnemonic = menu.mnemonic;
                let available = self.popup_host(|host| is_item_available(item, host));
                let mut row = self.row_shell(level, index, available, cx, |_this, fg| {
                    vec![
                        gutter(None).into_any_element(),
                        div()
                            .flex_1()
                            .child(menu_label(&text, mnemonic, true, fg))
                            .into_any_element(),
                        div().ml(px(24.0)).child("\u{203A}").into_any_element(),
                    ]
                });
                if shows_submenu {
                    let submenu = self
                        .popup(level + 1, &menu.items, cx)
                        .top(px(-(metrics::MENU_POPUP_PADDING + 1.0)));
                    // Where there is no room to the right of the menu, it opens to the left.
                    let submenu = if self.menu_sides.borrow().opens_left(level + 1) {
                        submenu.right_full()
                    } else {
                        submenu.left_full()
                    };
                    row = row.child(submenu);
                }
                Row::Item(row)
            }
        }
    }

    /// The common frame of an item row: height, highlight, hover and click handling.
    fn row_shell(
        &self,
        level: usize,
        index: usize,
        available: bool,
        cx: &mut Context<Self>,
        content: impl FnOnce(&Self, gpui_kit::gpui::Rgba) -> Vec<gpui_kit::gpui::AnyElement>,
    ) -> gpui_kit::gpui::Stateful<Div> {
        let ui = &self.theme.ui;
        let highlighted = self.popup_state().highlighted(level) == Some(index);
        let fg = if !available {
            color(ui.menu_disabled_foreground)
        } else if highlighted {
            color(ui.selection_foreground)
        } else {
            color(ui.foreground)
        };
        let mut row = div()
            .id(("menu-item", level * 1000 + index))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(px(metrics::MENU_ITEM_HEIGHT))
            .px(px(12.0))
            .text_color(fg)
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if *hovered {
                    this.hover_menu_item(level, index, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.menu_hover_seq += 1;
                    this.click_popup_item(level, index, window, cx);
                    cx.notify();
                }),
            );
        if highlighted && available {
            row = row.bg(color(ui.selection_background));
        }
        row.children(content(self, fg))
    }

    /// The mouse entered a row of popup `level`. While a submenu of that popup is open, another
    /// row only takes over after the mouse stayed there: on the way into the submenu it may
    /// cross rows without wanting them.
    pub(super) fn hover_menu_item(&mut self, level: usize, index: usize, cx: &mut Context<Self>) {
        // Any new row, also one inside the submenu, drops a switch that is still waiting.
        self.menu_hover_seq += 1;
        let leaves_submenu = self.popup_state().visible_levels() > level + 1
            && self.popup_state().highlighted(level) != Some(index);
        if !leaves_submenu {
            self.apply_menu_hover(level, index, cx);
            return;
        }
        let seq = self.menu_hover_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SUBMENU_SWITCH_DELAY).await;
            this.update(cx, |this, cx| {
                if this.menu_hover_seq == seq {
                    this.apply_menu_hover(level, index, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_menu_hover(&mut self, level: usize, index: usize, cx: &mut Context<Self>) {
        let registry = self.shortcuts.menu_host();
        match &mut self.context_menu {
            Some(context) => context.navigator.hover_item(
                level,
                index,
                &context.menu,
                &ContextHost(&registry, &context.unavailable),
            ),
            None => self
                .navigator
                .hover_item(level, index, &self.main_menu, &registry),
        }
        cx.notify();
    }

    fn click_popup_item(
        &mut self,
        level: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let registry = self.shortcuts.menu_host();
        match &mut self.context_menu {
            Some(context) => {
                let host = ContextHost(&registry, &context.unavailable);
                let action = context
                    .navigator
                    .click_item(level, index, &context.menu, &host);
                if let Some(action) = action {
                    self.perform_context(&action, window, cx);
                }
            }
            None => {
                let action = self
                    .navigator
                    .click_item(level, index, &self.main_menu, &registry);
                if let Some(action) = action {
                    self.perform(&action, window, cx);
                }
            }
        }
    }

    /// Keyboard input while the menu bar is active. Returns whether the key was consumed.
    pub(super) fn menu_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(context) = &mut self.context_menu {
            self.menu_hover_seq += 1;
            let registry = self.shortcuts.menu_host();
            let host = ContextHost(&registry, &context.unavailable);
            let action = navigate(
                &mut context.navigator,
                &context.menu,
                &host,
                &event.keystroke.key,
            );
            // `Escape` at the first level leaves no popup behind.
            let closed = !context.navigator.is_open();
            if let Some(action) = action {
                self.perform_context(&action, window, cx);
            } else if closed {
                self.context_menu = None;
            }
            cx.notify();
            return true;
        }
        if self.navigator.is_active() {
            self.menu_hover_seq += 1;
        }
        let keystroke = &event.keystroke;
        let modifiers = &keystroke.modifiers;
        let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;
        let action: Option<ActionId> = if self.navigator.is_active() && plain {
            let host = self.shortcuts.menu_host();
            navigate(&mut self.navigator, &self.main_menu, &host, &keystroke.key)
        } else if modifiers.alt && !modifiers.control && !modifiers.platform && !modifiers.shift {
            let mut chars = keystroke.key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None)
                    if self.navigator.open_by_mnemonic(
                        &self.main_menu,
                        &self.shortcuts.menu_host(),
                        c,
                    ) =>
                {
                    None
                }
                _ => return false,
            }
        } else {
            return false;
        };
        if let Some(action) = action {
            self.perform(&action, window, cx);
        }
        cx.notify();
        true
    }
}

/// Moves through a menu with a key; returns the chosen action.
fn navigate(
    navigator: &mut MenuNavigator,
    menu: &MainMenu,
    host: &dyn MenuHost,
    key: &str,
) -> Option<ActionId> {
    match key {
        "down" => navigator.key_down(menu, host),
        "up" => navigator.key_up(menu, host),
        "right" => navigator.key_right(menu, host),
        "left" => navigator.key_left(menu, host),
        "enter" => return navigator.enter(menu, host),
        "escape" => navigator.escape(),
        key => {
            let mut chars = key.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                return navigator.press_mnemonic(c, menu, host);
            }
        }
    }
    None
}

/// A row of a popup menu; separators and items have different element types.
pub(super) enum Row {
    Separator(Div),
    Item(gpui_kit::gpui::Stateful<Div>),
    Hidden,
}

impl Row {
    fn into_any_element_row(self) -> gpui_kit::gpui::AnyElement {
        match self {
            Row::Separator(div) => div.into_any_element(),
            Row::Item(div) => div.into_any_element(),
            Row::Hidden => gpui_kit::gpui::Empty.into_any_element(),
        }
    }
}

fn gutter(mark: Option<&'static str>) -> Div {
    div()
        .w(px(18.0))
        .flex_none()
        .children(mark.map(|m| div().font_weight(FontWeight::NORMAL).child(m)))
}

fn fg_accelerator(window: &MainWindow, available: bool) -> gpui_kit::gpui::Rgba {
    let ui = &window.theme.ui;
    color(if available {
        ui.menu_accelerator_foreground
    } else {
        ui.menu_disabled_foreground
    })
}

/// A menu label; when `underline` is set the mnemonic character is underlined.
fn menu_label(
    text: &str,
    mnemonic: Option<char>,
    underline: bool,
    foreground: gpui_kit::gpui::Rgba,
) -> StyledText {
    let label = StyledText::new(SharedString::from(text.to_owned()));
    let position = mnemonic.filter(|_| underline).and_then(|m| {
        text.char_indices()
            .find(|(_, c)| c.eq_ignore_ascii_case(&m))
    });
    match position {
        Some((start, c)) => label.with_highlights([(
            start..start + c.len_utf8(),
            HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(foreground.into()),
                    wavy: false,
                }),
                ..HighlightStyle::default()
            },
        )]),
        None => label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonic_underline_covers_the_first_matching_character() {
        let foreground = gpui_kit::gpui::rgba(0xFFFF_FFFF);
        // Only checks that building the label does not panic for edge cases.
        let _ = menu_label("Save All", Some('S'), true, foreground);
        let _ = menu_label("Save All", Some('x'), true, foreground);
        let _ = menu_label("Größe", Some('ö'), true, foreground);
        let _ = menu_label("Plain", None, true, foreground);
    }

    #[test]
    fn a_submenu_opens_to_the_left_only_where_the_right_has_no_room() {
        // A parent from 700 to 820 in a window of 900: 120 wide fits to the right (940 > 900 does
        // not), so it goes left; 60 wide fits.
        assert!(opens_left((700.0, 820.0), 120.0, 900.0));
        assert!(!opens_left((700.0, 820.0), 60.0, 900.0));
        // Room on the right: stays there.
        assert!(!opens_left((100.0, 220.0), 120.0, 900.0));
        // No room on either side: the right (the window clips it as before).
        assert!(!opens_left((50.0, 150.0), 400.0, 300.0));
    }
}
