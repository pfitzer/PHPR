//! The `Debug` tool window: the call stack on the left, the variables of the selected frame on
//! the right and the buttons that let the stopped script run on.

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, Render, Rgba, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, anchored, deferred, div, px, rgba,
};
use phpr_debug::Property;
use phpr_syntax::HighlightGroup;

use crate::find_dialog::KEY_CONTEXT;
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::text_field::{FieldKey, TextField};
use crate::theme::{Theme, ThemeKind};
use crate::window::color;

/// What a piece of a variable's text is, so it gets its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpanClass {
    /// The name of the variable and the punctuation around it.
    Name,
    /// The `{type}` tag and counts.
    Muted,
    /// A string value.
    String,
    /// An integer or float value.
    Number,
    /// `true`, `false` and `null`.
    Constant,
    /// What went wrong.
    Error,
}

/// A piece of text of one class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) text: String,
    pub(crate) class: SpanClass,
}

impl Span {
    pub(crate) fn new(text: impl Into<String>, class: SpanClass) -> Span {
        Span {
            text: text.into(),
            class,
        }
    }

    /// A complaint.
    pub(crate) fn new_error(text: impl Into<String>) -> Span {
        Span::new(text, SpanClass::Error)
    }
}

/// The colors of the pieces. PhpStorm draws values like code, so the syntax colors of the theme
/// are used: its color scheme has no keys of its own for the debugger's values.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ValueColors {
    name: Rgba,
    muted: Rgba,
    string: Rgba,
    number: Rgba,
    constant: Rgba,
    error: Rgba,
}

impl ValueColors {
    pub(crate) fn new(theme: &Theme, kind: ThemeKind) -> ValueColors {
        let syntax = kind.syntax_theme();
        let group = |group| rgba((syntax.style(group).foreground.to_hex() << 8) | 0xFF);
        ValueColors {
            name: color(theme.editor.foreground),
            muted: color(theme.ui.menu_disabled_foreground),
            string: group(HighlightGroup::String),
            number: group(HighlightGroup::Number),
            constant: group(HighlightGroup::BuiltinConstant),
            error: color(theme.editor.error),
        }
    }

    fn of(&self, class: SpanClass) -> Rgba {
        match class {
            SpanClass::Name => self.name,
            SpanClass::Muted => self.muted,
            SpanClass::String => self.string,
            SpanClass::Number => self.number,
            SpanClass::Constant => self.constant,
            SpanClass::Error => self.error,
        }
    }
}

/// The pieces in a row, each in its color.
pub(crate) fn spans_element(spans: &[Span], colors: &ValueColors) -> Div {
    div()
        .flex()
        .flex_row()
        .whitespace_nowrap()
        .children(spans.iter().map(|span| {
            div()
                .flex_none()
                .text_color(colors.of(span.class))
                .child(SharedString::from(span.text.clone()))
        }))
}

/// Children Xdebug sends per page (`xdebug.var_display_max_children`).
const PAGE_SIZE: usize = 32;

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DebugViewEvent {
    /// A button was pressed: the id of the action to perform.
    Action(&'static str),
    /// A frame of the call stack was chosen (index into the stack).
    SelectFrame(usize),
    /// `+` in the Watches pane: the user wants to add a watch.
    AddWatch,
    /// `x` on a watch (index into the watches).
    RemoveWatch(usize),
    /// `Enter` in the evaluate bar: evaluate the expression.
    Evaluate(String),
    /// `Ctrl+Shift+Enter` in the evaluate bar, or `Add to Watches` on a variable.
    AddWatchExpression(String),
    /// A watch was edited in place.
    EditWatch {
        /// The index of the watch.
        index: usize,
        /// The new expression.
        expression: String,
    },
    /// The user clicked into the view to type: the window gives it the keyboard.
    Focused,
    /// A variable was opened that has children that are not there yet.
    LoadChildren {
        /// The frame whose variable it is.
        frame: u32,
        /// Xdebug's context of the variable: 0 for locals, 1 for superglobals.
        context: u32,
        /// The expression of the variable.
        full_name: String,
        /// The page of children to load, from 0.
        page: u32,
    },
}

/// A frame as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrameRow {
    /// Xdebug's level, 0 for the innermost frame.
    pub(crate) level: u32,
    /// The function, such as `App\Cart->add`.
    pub(crate) function: String,
    /// File name and line, such as `Cart.php:25`.
    pub(crate) place: String,
}

/// A variable in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    name: String,
    full_name: String,
    kind: String,
    class_name: Option<String>,
    value: Option<String>,
    num_children: usize,
    children: Vec<Node>,
    expanded: bool,
    /// The first page was asked for, so a second click does not ask again.
    requested: bool,
    /// Xdebug's context: 0 for locals, 1 for superglobals.
    context: u32,
}

impl Node {
    pub(crate) fn from_property(property: &Property) -> Node {
        let children: Vec<Node> = property.children.iter().map(Node::from_property).collect();
        Node {
            name: property.name.clone(),
            full_name: property.full_name.clone(),
            kind: property.kind.clone(),
            class_name: property.class_name.clone(),
            value: property.value.clone(),
            num_children: property.num_children as usize,
            requested: !children.is_empty(),
            children,
            expanded: false,
            context: 0,
        }
    }

    /// The node and its children belong to this context of Xdebug.
    pub(crate) fn in_context(mut self, context: u32) -> Node {
        self.context = context;
        self.children = self
            .children
            .into_iter()
            .map(|c| c.in_context(context))
            .collect();
        self
    }

    /// A superglobal that PhpStorm leaves out by default: an array without elements.
    fn is_empty_array(&self) -> bool {
        self.kind == "array" && self.num_children == 0
    }

    /// The node of an evaluation, shown under `name`. A value that was read with `property_get`
    /// has an expression of its own, so its children can be asked for; the answer of `eval` has
    /// none, and only the children that came with it are shown.
    pub(crate) fn from_result(name: &str, property: &Property, context: u32) -> Node {
        let mut node = Node::from_property(property).in_context(context);
        node.name = name.to_owned();
        if node.full_name.is_empty() {
            node.num_children = node.children.len();
        }
        node
    }

    /// A watch that has no value yet.
    pub(crate) fn pending(expression: &str) -> Node {
        Node::message(expression, "pending", "")
    }

    /// An expression that could not be evaluated.
    pub(crate) fn failed(expression: &str, message: &str) -> Node {
        Node::message(expression, "error", message)
    }

    fn message(name: &str, kind: &str, text: &str) -> Node {
        Node {
            name: name.to_owned(),
            full_name: String::new(),
            kind: kind.to_owned(),
            class_name: None,
            value: Some(text.to_owned()),
            num_children: 0,
            children: Vec::new(),
            expanded: false,
            requested: true,
            context: 0,
        }
    }

    /// The expression that reads the value again, if there is one.
    fn expression(&self) -> Option<&str> {
        (!self.full_name.is_empty()).then_some(self.full_name.as_str())
    }

    /// What `Copy Value` puts on the clipboard: the value itself, a string without its quotes.
    pub(crate) fn copy_text(&self) -> String {
        let value = self.value.clone().unwrap_or_default();
        match self.kind.as_str() {
            "bool" => (if value == "1" { "true" } else { "false" }).to_owned(),
            "null" => "null".to_owned(),
            "string" | "int" | "float" | "error" => value,
            _ => self
                .spans()
                .into_iter()
                .skip(2)
                .map(|span| span.text)
                .collect(),
        }
    }

    /// The node and the children that came with it as indented lines, for places that show a
    /// result without a tree: at most `limit` lines.
    pub(crate) fn lines(&self, limit: usize) -> Vec<(usize, Vec<Span>)> {
        fn walk(node: &Node, depth: usize, limit: usize, out: &mut Vec<(usize, Vec<Span>)>) {
            if out.len() >= limit {
                return;
            }
            out.push((depth, node.spans()));
            for child in &node.children {
                walk(child, depth + 1, limit, out);
            }
        }
        let mut out = Vec::new();
        walk(self, 0, limit, &mut out);
        out
    }

    /// `$sku = {string} "KB-100"`, like PhpStorm's variables list, in pieces to color.
    pub(crate) fn spans(&self) -> Vec<Span> {
        use SpanClass::{Constant, Muted, Name, Number, String};
        let value = self.value.clone().unwrap_or_default();
        let mut spans = vec![Span::new(self.name.clone(), Name), Span::new(" = ", Name)];
        match self.kind.as_str() {
            // PhpStorm shows a string by its quotes alone.
            "string" => spans.push(Span::new(format!("\"{value}\""), String)),
            "bool" => {
                spans.push(Span::new("{bool} ", Muted));
                spans.push(Span::new(
                    if value == "1" { "true" } else { "false" },
                    Constant,
                ));
            }
            "null" => spans.push(Span::new("null", Constant)),
            "pending" => spans.push(Span::new("...", Muted)),
            "error" => spans.push(Span::new(value, SpanClass::Error)),
            "uninitialized" => spans.push(Span::new("{uninitialized}", Muted)),
            "array" => spans.push(Span::new(
                format!("{{array[{}]}}", self.num_children),
                Muted,
            )),
            "object" => {
                let class = self.class_name.as_deref().unwrap_or("object");
                spans.push(Span::new(format!("{{{class}}}"), Muted));
            }
            "int" | "float" => {
                spans.push(Span::new(format!("{{{}}} ", self.kind), Muted));
                spans.push(Span::new(value, Number));
            }
            other => {
                spans.push(Span::new(format!("{{{other}}} "), Muted));
                spans.push(Span::new(value, Name));
            }
        }
        spans
    }

    /// The text of [`Node::spans`].
    #[cfg(test)]
    pub(crate) fn label(&self) -> String {
        self.spans().into_iter().map(|span| span.text).collect()
    }

    fn expandable(&self) -> bool {
        self.num_children > 0
    }

    /// Whether children are still missing.
    fn has_more(&self) -> bool {
        self.children.len() < self.num_children
    }

    /// The page to ask for next.
    fn next_page(&self) -> u32 {
        u32::try_from(self.children.len().div_ceil(PAGE_SIZE)).unwrap_or(u32::MAX)
    }
}

/// What a row of the tree stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RowKind {
    Variable,
    /// `... more`, to load the next page of the parent.
    More,
}

/// A row of the flattened tree.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    depth: usize,
    /// Indexes from the root to the node (to its parent for [`RowKind::More`]).
    path: Vec<usize>,
    kind: RowKind,
    spans: Vec<Span>,
    expandable: bool,
    expanded: bool,
}

/// The rows to show: every open node is followed by its children.
fn rows(nodes: &[Node]) -> Vec<Row> {
    fn walk(nodes: &[Node], depth: usize, path: &mut Vec<usize>, out: &mut Vec<Row>) {
        for (index, node) in nodes.iter().enumerate() {
            path.push(index);
            out.push(Row {
                depth,
                path: path.clone(),
                kind: RowKind::Variable,
                spans: node.spans(),
                expandable: node.expandable(),
                expanded: node.expanded,
            });
            if node.expanded {
                walk(&node.children, depth + 1, path, out);
                if node.has_more() && node.requested {
                    out.push(Row {
                        depth: depth + 1,
                        path: path.clone(),
                        kind: RowKind::More,
                        spans: vec![Span::new("... more", SpanClass::Muted)],
                        expandable: false,
                        expanded: false,
                    });
                }
            }
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(nodes, 0, &mut Vec::new(), &mut out);
    out
}

fn node_at<'a>(nodes: &'a mut [Node], path: &[usize]) -> Option<&'a mut Node> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get_mut(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        node_at(&mut node.children, rest)
    }
}

/// Gives every node that is `name` the children that arrived: a first page replaces them, later
/// pages add to them.
fn fill(nodes: &mut [Node], name: &str, page: u32, fresh: &[Node]) {
    for node in nodes {
        if node.full_name == name {
            if page == 0 {
                node.children = fresh.to_vec();
            } else {
                node.children.extend(fresh.iter().cloned());
            }
            node.requested = true;
        } else {
            fill(&mut node.children, name, page, fresh);
        }
    }
}

fn node_ref<'a>(nodes: &'a [Node], path: &[usize]) -> Option<&'a Node> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        node_ref(&node.children, rest)
    }
}

#[cfg(test)]
fn find<'a>(nodes: &'a mut [Node], full_name: &str) -> Option<&'a mut Node> {
    for node in nodes {
        if node.full_name == full_name {
            return Some(node);
        }
        if let Some(found) = find(&mut node.children, full_name) {
            return Some(found);
        }
    }
    None
}

/// The content of the Debug tool window.
pub(crate) struct DebugView {
    theme: Theme,
    colors: ValueColors,
    focus: FocusHandle,
    frames: Vec<FrameRow>,
    selected: usize,
    variables: Vec<Node>,
    /// A session exists; without one the window says so.
    connected: bool,
    /// The script is stopped, so it can be told to run on.
    paused: bool,
    /// The watched expressions with their latest values.
    watches: Vec<Node>,
    /// The value of the last expression of the evaluate bar.
    result: Option<Node>,
    /// The text of the evaluate bar, and whether it has the keyboard.
    input: TextField,
    input_active: bool,
    /// The watch that is being edited, with its text.
    editing: Option<(usize, TextField)>,
    /// The watch the `Delete` key removes.
    selected_watch: Option<usize>,
    menu: Option<Menu>,
}

/// The three lists of nodes the view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeList {
    /// The result of the evaluate bar.
    Result,
    /// The variables of the chosen frame.
    Variables,
    /// The watched expressions.
    Watches,
}

impl TreeList {
    fn name(self) -> &'static str {
        match self {
            TreeList::Result => "result",
            TreeList::Variables => "variable",
            TreeList::Watches => "watch",
        }
    }
}

/// A click on a row of one of the lists.
struct RowClick {
    list: TreeList,
    /// The frame whose variables are shown.
    frame: u32,
    /// Indexes from the root of the list to the node.
    path: Vec<usize>,
    kind: RowKind,
    /// 1 for a click, 2 for a double click.
    count: usize,
}

/// The context menu of a variable.
#[derive(Debug, Clone, PartialEq)]
struct Menu {
    list: TreeList,
    path: Vec<usize>,
    at: Point<Pixels>,
}

/// What a menu item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuItem {
    AddToWatches,
    CopyValue,
    RemoveWatch,
}

impl EventEmitter<DebugViewEvent> for DebugView {}

impl Focusable for DebugView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DebugView {
    pub(crate) fn new(theme: Theme, kind: ThemeKind, cx: &mut Context<Self>) -> DebugView {
        DebugView {
            colors: ValueColors::new(&theme, kind),
            theme,
            focus: cx.focus_handle(),
            frames: Vec::new(),
            selected: 0,
            variables: Vec::new(),
            connected: false,
            paused: false,
            watches: Vec::new(),
            result: None,
            input: TextField::new(),
            input_active: false,
            editing: None,
            selected_watch: None,
            menu: None,
        }
    }

    /// Replaces the watched expressions; their values are asked for again.
    pub(crate) fn set_watches(&mut self, expressions: Vec<String>, cx: &mut Context<Self>) {
        self.watches = expressions.iter().map(|e| Node::pending(e)).collect();
        self.editing = None;
        self.selected_watch = None;
        cx.notify();
    }

    /// Takes the value of a watch (every watch of that expression).
    pub(crate) fn set_watch_value(
        &mut self,
        expression: &str,
        value: Result<&Property, String>,
        context: u32,
        cx: &mut Context<Self>,
    ) {
        for watch in self.watches.iter_mut().filter(|w| w.name == expression) {
            *watch = match &value {
                Ok(property) => Node::from_result(expression, property, context),
                Err(message) => Node::failed(expression, message),
            };
        }
        cx.notify();
    }

    /// Takes the value of the expression of the evaluate bar.
    pub(crate) fn set_result(
        &mut self,
        value: Result<&Property, String>,
        context: u32,
        cx: &mut Context<Self>,
    ) {
        self.result = Some(match value {
            Ok(property) => Node::from_result("result", property, context),
            Err(message) => Node::failed("result", &message),
        });
        cx.notify();
    }

    /// The script stopped: show the stack with its innermost frame chosen.
    pub(crate) fn stopped(&mut self, frames: Vec<FrameRow>, cx: &mut Context<Self>) {
        self.frames = frames;
        self.selected = 0;
        self.variables.clear();
        self.result = None;
        self.connected = true;
        self.paused = true;
        cx.notify();
    }

    /// The script runs: the old stack and variables are no longer true.
    pub(crate) fn running(&mut self, cx: &mut Context<Self>) {
        self.paused = false;
        self.result = None;
        for watch in &mut self.watches {
            *watch = Node::pending(&watch.name);
        }
        cx.notify();
    }

    /// The session ended.
    pub(crate) fn ended(&mut self, cx: &mut Context<Self>) {
        self.frames.clear();
        self.variables.clear();
        self.result = None;
        self.connected = false;
        self.paused = false;
        cx.notify();
    }

    /// Chooses a frame (also when the window did it).
    pub(crate) fn select_frame(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.frames.len() {
            self.selected = index;
            self.variables.clear();
            self.result = None;
            cx.notify();
        }
    }

    /// The level of the chosen frame.
    pub(crate) fn selected_level(&self) -> u32 {
        self.frames
            .get(self.selected)
            .map_or(0, |frame| frame.level)
    }

    /// Takes the variables of a frame, or the children of one of them. Answers for a frame that is
    /// no longer chosen are dropped.
    pub(crate) fn set_variables(
        &mut self,
        frame: u32,
        context: u32,
        parent: Option<&str>,
        page: u32,
        properties: &[Property],
        cx: &mut Context<Self>,
    ) {
        if frame != self.selected_level() {
            return;
        }
        let nodes = properties
            .iter()
            .map(|property| Node::from_property(property).in_context(context));
        match parent {
            // The superglobals follow the locals in the same list; PhpStorm leaves out the empty
            // ones by default.
            None if context == 1 => {
                self.variables.retain(|node| node.context != 1);
                self.variables
                    .extend(nodes.filter(|node| !node.is_empty_array()));
            }
            None => {
                let superglobals: Vec<Node> = self
                    .variables
                    .drain(..)
                    .filter(|node| node.context == 1)
                    .collect();
                self.variables = nodes.collect();
                self.variables.extend(superglobals);
            }
            Some(name) => {
                // The same variable can be in the list, the watches and the result.
                let fresh: Vec<Node> = nodes.collect();
                fill(&mut self.variables, name, page, &fresh);
                fill(&mut self.watches, name, page, &fresh);
                if let Some(result) = &mut self.result {
                    fill(std::slice::from_mut(result), name, page, &fresh);
                }
            }
        }
        cx.notify();
    }

    fn press(
        &self,
        id: &'static str,
        name: IconName,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let tint = if enabled {
            color(ui.foreground)
        } else {
            color(ui.menu_disabled_foreground)
        };
        let button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.0))
            .h(px(26.0))
            .rounded(px(4.0))
            .child(icon(name, SMALL_ICON_SIZE, tint));
        if enabled {
            button
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    cx.emit(DebugViewEvent::Action(id));
                }))
        } else {
            button
        }
    }
}

impl Render for DebugView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        if !self.connected {
            return div()
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(color(editor.background))
                .text_color(color(ui.menu_disabled_foreground))
                .child("Nothing is being debugged. Start listening for debug connections in the Run menu.")
                .into_any_element();
        }
        let paused = self.paused;
        let border = color(ui.border);
        let selected_background = color(editor.selection_background);
        let muted = color(ui.menu_disabled_foreground);
        let normal = color(editor.foreground);

        // The ids are PhpStorm's action ids; the window performs them.
        let side = div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .p(px(3.0))
            .border_r_1()
            .border_color(border)
            .child(self.press("Resume", IconName::Play, paused, cx))
            .child(self.press("Stop", IconName::Square, true, cx));
        let steps = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .p(px(3.0))
            .border_b_1()
            .border_color(border)
            .child(self.press("ShowExecutionPoint", IconName::Crosshair, paused, cx))
            .child(self.press("StepOver", IconName::RedoDot, paused, cx))
            .child(self.press("StepInto", IconName::ArrowDownToDot, paused, cx))
            .child(self.press("StepOut", IconName::ArrowUpFromDot, paused, cx))
            .child(self.press("RunToCursor", IconName::ArrowRightToLine, paused, cx));

        let frames = self.frames.iter().enumerate().map(|(index, frame)| {
            let mut row = div()
                .id(SharedString::from(format!("debug-frame-{index}")))
                .flex()
                .flex_row()
                .gap(px(8.0))
                .px(px(8.0))
                .min_h(px(20.0))
                .whitespace_nowrap()
                .child(SharedString::from(frame.function.clone()))
                .child(
                    div()
                        .text_color(muted)
                        .child(SharedString::from(frame.place.clone())),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.select_frame(index, cx);
                    cx.emit(DebugViewEvent::SelectFrame(index));
                }));
            if index == self.selected {
                row = row.bg(selected_background);
            }
            row
        });
        let frames = div()
            .id("debug-frames")
            .flex()
            .flex_col()
            .w(px(320.0))
            .flex_none()
            .border_r_1()
            .border_color(border)
            .overflow_y_scroll()
            .py(px(4.0))
            .children(frames);

        let level = self.selected_level();
        let bar = self.evaluate_bar(cx);
        let result_rows = self.tree(TreeList::Result, level, cx);
        let variable_rows = self.tree(TreeList::Variables, level, cx);
        let variables = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .child(bar)
            .child(
                div()
                    .id("debug-variables")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_scroll()
                    .py(px(4.0))
                    .font_family("JetBrains Mono")
                    .children(result_rows)
                    .children(variable_rows),
            );

        let watch_rows = self.tree(TreeList::Watches, level, cx);
        let watches = div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .flex_none()
            .border_l_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(8.0))
                    .min_h(px(22.0))
                    .text_color(muted)
                    .child("Watches")
                    .child(
                        div()
                            .id("debug-add-watch")
                            .px(px(4.0))
                            .hover(move |style| style.text_color(normal))
                            .child("+")
                            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                cx.emit(DebugViewEvent::AddWatch);
                            })),
                    ),
            )
            .child(
                div()
                    .id("debug-watch-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_scroll()
                    .font_family("JetBrains Mono")
                    .children(watch_rows),
            );

        let mut root = div()
            .id("debug-view")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_row()
            .bg(color(editor.background))
            .text_color(normal)
            // Typed text must reach the fields, not the widget library's Tab and Ctrl+C.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                    if this.menu.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(side)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(steps)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_h(px(0.0))
                            .child(frames)
                            .child(variables)
                            .child(watches),
                    ),
            );
        if self.input_active || self.editing.is_some() {
            root = root.key_context(KEY_CONTEXT);
        }
        root.children(self.menu_overlay(cx)).into_any_element()
    }
}

impl DebugView {
    fn nodes_mut(&mut self, list: TreeList) -> &mut [Node] {
        match list {
            TreeList::Variables => &mut self.variables,
            TreeList::Watches => &mut self.watches,
            TreeList::Result => match self.result.as_mut() {
                Some(node) => std::slice::from_mut(node),
                None => &mut [],
            },
        }
    }

    fn nodes(&self, list: TreeList) -> &[Node] {
        match list {
            TreeList::Variables => &self.variables,
            TreeList::Watches => &self.watches,
            TreeList::Result => self.result.as_slice(),
        }
    }

    /// A click into the evaluate bar: it takes the keyboard.
    fn focus_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_active = true;
        self.editing = None;
        self.menu = None;
        self.take_keyboard(window, cx);
        cx.notify();
    }

    /// Takes the keyboard for the evaluate bar or a watch that is edited.
    fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.emit(DebugViewEvent::Focused);
    }

    /// A click on a variable opens or closes it; on `... more` it loads the next page. A double
    /// click on a watch edits it.
    fn click_row(&mut self, click: &RowClick, window: &mut Window, cx: &mut Context<Self>) {
        let RowClick {
            list,
            frame,
            path,
            kind,
            count: click_count,
        } = click;
        let (list, frame, path, kind, click_count) =
            (*list, *frame, path.as_slice(), kind, *click_count);
        self.menu = None;
        self.input_active = false;
        self.editing = None;
        self.selected_watch = None;
        self.take_keyboard(window, cx);
        if list == TreeList::Watches && path.len() == 1 && *kind == RowKind::Variable {
            self.selected_watch = Some(path[0]);
            if click_count >= 2 {
                let text = self.watches.get(path[0]).map(|w| w.name.clone());
                self.editing = text.map(|text| (path[0], TextField::with_text(&text)));
                cx.notify();
                return;
            }
        }
        let Some(node) = node_at(self.nodes_mut(list), path) else {
            return;
        };
        match kind {
            RowKind::More => {
                let (full_name, page) = (node.full_name.clone(), node.next_page());
                let context = node.context;
                cx.emit(DebugViewEvent::LoadChildren {
                    frame,
                    context,
                    full_name,
                    page,
                });
            }
            RowKind::Variable if node.expandable() => {
                node.expanded = !node.expanded;
                if node.expanded && !node.requested {
                    node.requested = true;
                    let (full_name, context) = (node.full_name.clone(), node.context);
                    cx.emit(DebugViewEvent::LoadChildren {
                        frame,
                        context,
                        full_name,
                        page: 0,
                    });
                }
            }
            RowKind::Variable => {}
        }
        cx.notify();
    }

    /// Keys while the evaluate bar or a watch has the keyboard; `true` if the key was used.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if let Some((index, field)) = &mut self.editing {
            let index = *index;
            match key {
                "enter" => {
                    let expression = field.text().trim().to_owned();
                    self.editing = None;
                    if !expression.is_empty() {
                        cx.emit(DebugViewEvent::EditWatch { index, expression });
                    }
                }
                "escape" => self.editing = None,
                _ => {
                    if field.handle_key(event, cx) == FieldKey::Ignored {
                        return false;
                    }
                }
            }
            cx.notify();
            return true;
        }
        if self.input_active {
            let text = self.input.text().trim().to_owned();
            match key {
                "enter" if modifiers.control && modifiers.shift => {
                    if !text.is_empty() {
                        cx.emit(DebugViewEvent::AddWatchExpression(text));
                        self.input = TextField::new();
                    }
                }
                "enter" if !modifiers.control && !modifiers.alt => {
                    if !text.is_empty() {
                        cx.emit(DebugViewEvent::Evaluate(text));
                    }
                }
                "escape" => self.input_active = false,
                _ => {
                    if self.input.handle_key(event, cx) == FieldKey::Ignored {
                        return false;
                    }
                }
            }
            cx.notify();
            return true;
        }
        if matches!(key, "delete" | "backspace")
            && let Some(index) = self.selected_watch.take()
        {
            cx.emit(DebugViewEvent::RemoveWatch(index));
            cx.notify();
            return true;
        }
        false
    }

    /// The line above the variables that takes an expression.
    fn evaluate_bar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = &self.theme.ui;
        let (before, after) = self.input.split();
        let empty = before.is_empty() && after.is_empty();
        let mut bar = div()
            .id("debug-evaluate-bar")
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .h(px(26.0))
            .px(px(8.0))
            .border_b_1()
            .border_color(color(ui.border))
            .font_family("JetBrains Mono")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    this.focus_bar(window, cx);
                    cx.stop_propagation();
                }),
            );
        if empty && !self.input_active {
            return bar
                .text_color(color(ui.menu_disabled_foreground))
                .child("Evaluate expression (Enter) or add a watch (Ctrl+Shift+Enter)");
        }
        bar = bar.child(SharedString::from(before));
        if self.input_active {
            bar = bar.child(div().w(px(1.0)).h(px(16.0)).bg(color(ui.foreground)));
        }
        bar.child(SharedString::from(after))
    }

    /// The rows of one of the lists.
    fn tree(&self, list: TreeList, frame: u32, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let muted = color(ui.menu_disabled_foreground);
        let normal = color(editor.foreground);
        let selected_background = color(editor.selection_background);
        let colors = self.colors;
        rows(self.nodes(list))
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let top_watch =
                    list == TreeList::Watches && row.depth == 0 && row.kind == RowKind::Variable;
                let editing = match &self.editing {
                    Some((at, field)) if top_watch && *at == row.path[0] => Some(field.split()),
                    _ => None,
                };
                let selected = top_watch && self.selected_watch == Some(row.path[0]);
                let marker = if !row.expandable {
                    " "
                } else if row.expanded {
                    "\u{25BE}"
                } else {
                    "\u{25B8}"
                };
                let content: AnyElement = match editing {
                    Some((before, after)) => div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .px(px(4.0))
                        .border_1()
                        .border_color(color(ui.tab_selected_underline))
                        .child(SharedString::from(before))
                        .child(div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground)))
                        .child(SharedString::from(after))
                        .into_any_element(),
                    None => spans_element(&row.spans, &colors).into_any_element(),
                };
                let (path, kind) = (row.path.clone(), row.kind.clone());
                let (menu_path, watch_index) = (row.path.clone(), row.path[0]);
                let mut line = div()
                    .id(SharedString::from(format!("debug-{}-{index}", list.name())))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pl(px(8.0 + 14.0 * row.depth as f32))
                    .pr(px(4.0))
                    .min_h(px(20.0))
                    .whitespace_nowrap()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            let click = RowClick {
                                list,
                                frame,
                                path: path.clone(),
                                kind: kind.clone(),
                                count: event.click_count,
                            };
                            this.click_row(&click, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.menu = Some(Menu {
                                list,
                                path: menu_path.clone(),
                                at: event.position,
                            });
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(10.0))
                                    .flex_none()
                                    .text_color(muted)
                                    .child(marker),
                            )
                            .child(content),
                    );
                if selected {
                    line = line.bg(selected_background);
                }
                if top_watch {
                    line = line.child(
                        div()
                            .id(SharedString::from(format!("debug-unwatch-{watch_index}")))
                            .px(px(4.0))
                            .text_color(muted)
                            .hover(move |style| style.text_color(normal))
                            .child("\u{00D7}")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_this, _event: &MouseDownEvent, _window, cx| {
                                    cx.emit(DebugViewEvent::RemoveWatch(watch_index));
                                    cx.stop_propagation();
                                }),
                            ),
                    );
                }
                line
            })
            .collect()
    }

    /// The context menu of a variable.
    fn menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let node = node_ref(self.nodes(menu.list), &menu.path)?;
        let ui = &self.theme.ui;
        let mut items = vec![
            (
                "Add to Watches",
                MenuItem::AddToWatches,
                node.expression().is_some(),
            ),
            ("Copy Value", MenuItem::CopyValue, true),
        ];
        if menu.list == TreeList::Watches && menu.path.len() == 1 {
            items.push(("Remove Watch", MenuItem::RemoveWatch, true));
        }
        let hover = color(ui.hover_background);
        let entries = items.into_iter().map(|(label, item, enabled)| {
            let entry = div()
                .id(SharedString::from(label))
                .px(px(12.0))
                .py(px(3.0))
                .child(label);
            if !enabled {
                return entry.text_color(color(ui.menu_disabled_foreground));
            }
            entry.hover(move |style| style.bg(hover)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    this.run_menu_item(item, cx);
                    cx.stop_propagation();
                }),
            )
        });
        let popup = div()
            .flex()
            .flex_col()
            .py(px(4.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .children(entries);
        Some(
            deferred(anchored().position(menu.at).snap_to_window().child(popup))
                .with_priority(1)
                .into_any_element(),
        )
    }

    fn run_menu_item(&mut self, item: MenuItem, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        let Some(node) = node_ref(self.nodes(menu.list), &menu.path) else {
            return;
        };
        match item {
            MenuItem::AddToWatches => {
                if let Some(expression) = node.expression() {
                    cx.emit(DebugViewEvent::AddWatchExpression(expression.to_owned()));
                }
            }
            MenuItem::CopyValue => {
                cx.write_to_clipboard(ClipboardItem::new_string(node.copy_text()))
            }
            MenuItem::RemoveWatch => cx.emit(DebugViewEvent::RemoveWatch(menu.path[0])),
        }
        cx.notify();
    }
}

#[cfg(test)]
impl DebugView {
    /// What the window shows, as text: the frames and the variables.
    pub(crate) fn summary(&self) -> (Vec<String>, Vec<String>) {
        (
            self.frames
                .iter()
                .map(|f| format!("{} {}", f.function, f.place))
                .collect(),
            self.variables.iter().map(Node::label).collect(),
        )
    }

    /// The watches as text: `$a = {int} 1`, or the complaint.
    pub(crate) fn watch_summary(&self) -> Vec<String> {
        self.watches.iter().map(Node::label).collect()
    }

    /// The result of the evaluate bar as text.
    pub(crate) fn result_summary(&self) -> Option<String> {
        self.result.as_ref().map(Node::label)
    }

    /// Puts text into the evaluate bar, as typing does; into a watch that is being edited it
    /// replaces the text.
    pub(crate) fn type_into_bar(&mut self, text: &str) {
        match &mut self.editing {
            Some((_, field)) => *field = TextField::with_text(text),
            None => {
                self.input.insert(text);
            }
        }
    }

    /// Whether the evaluate bar has the keyboard.
    pub(crate) fn bar_is_active(&self) -> bool {
        self.input_active
    }

    /// What a click into the evaluate bar does.
    pub(crate) fn click_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_bar(window, cx);
    }

    /// What a click on a watch does: it is chosen, and the view takes the keyboard.
    pub(crate) fn click_watch(
        &mut self,
        index: usize,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let click = RowClick {
            list: TreeList::Watches,
            frame: self.selected_level(),
            path: vec![index],
            kind: RowKind::Variable,
            count: clicks,
        };
        self.click_row(&click, window, cx);
    }

    /// Chooses an item of the context menu of the variable at `index`.
    pub(crate) fn variable_menu(&mut self, index: usize, add: bool, cx: &mut Context<Self>) {
        self.menu = Some(Menu {
            list: TreeList::Variables,
            path: vec![index],
            at: Point::default(),
        });
        self.run_menu_item(
            if add {
                MenuItem::AddToWatches
            } else {
                MenuItem::CopyValue
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn property(
        name: &str,
        kind: &str,
        value: Option<&str>,
        children: Vec<Property>,
        total: u32,
    ) -> Property {
        Property {
            name: name.to_owned(),
            full_name: format!("${name}"),
            kind: kind.to_owned(),
            class_name: (kind == "object").then(|| "App\\Cart".to_owned()),
            value: value.map(str::to_owned),
            num_children: total,
            children,
        }
    }

    #[test]
    fn labels_follow_phpstorms_variables_list() {
        let label = |p: Property| Node::from_property(&p).label();
        assert_eq!(
            label(property("sku", "string", Some("KB-100"), vec![], 0)),
            "sku = \"KB-100\""
        );
        assert_eq!(
            label(property("n", "int", Some("1"), vec![], 0)),
            "n = {int} 1"
        );
        assert_eq!(
            label(property("on", "bool", Some("1"), vec![], 0)),
            "on = {bool} true"
        );
        assert_eq!(
            label(property("off", "bool", Some("0"), vec![], 0)),
            "off = {bool} false"
        );
        assert_eq!(label(property("c", "null", None, vec![], 0)), "c = null");
        assert_eq!(
            label(property("items", "array", None, vec![], 3)),
            "items = {array[3]}"
        );
        assert_eq!(
            label(property("this", "object", None, vec![], 3)),
            "this = {App\\Cart}"
        );
    }

    #[test]
    fn the_pieces_of_a_value_get_their_classes() {
        use SpanClass::{Constant, Muted, Name, Number, String};
        let classes = |p: Property| {
            Node::from_property(&p)
                .spans()
                .into_iter()
                .map(|span| span.class)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            classes(property("s", "string", Some("x"), vec![], 0)),
            [Name, Name, String]
        );
        assert_eq!(
            classes(property("n", "int", Some("1"), vec![], 0)),
            [Name, Name, Muted, Number]
        );
        assert_eq!(
            classes(property("b", "bool", Some("1"), vec![], 0)),
            [Name, Name, Muted, Constant]
        );
        assert_eq!(
            classes(property("c", "null", None, vec![], 0)),
            [Name, Name, Constant]
        );
        assert_eq!(
            classes(property("a", "array", None, vec![], 2)),
            [Name, Name, Muted]
        );
    }

    #[test]
    fn empty_superglobal_arrays_are_left_out() {
        let empty = Node::from_property(&property("_GET", "array", None, vec![], 0));
        let full = Node::from_property(&property("_SERVER", "array", None, vec![], 64));
        let session = Node::from_property(&property("_SESSION", "object", None, vec![], 0));
        assert!(empty.is_empty_array());
        assert!(!full.is_empty_array());
        assert!(!session.is_empty_array());
        assert_eq!(full.in_context(1).context, 1);
    }

    #[test]
    fn a_value_that_was_read_keeps_its_expression_and_can_be_opened() {
        // `property_get` gives the value an expression of its own: its children can be asked for.
        let read = property("items", "array", None, vec![], 40);
        let node = Node::from_result("$this->items", &read, 0);
        assert_eq!(node.expression(), Some("$items"));
        assert!(node.expandable() && node.has_more());
        // `eval` gives none: only what came with the value is there to open.
        let mut run = property("items", "array", None, vec![], 40);
        run.full_name = String::new();
        let node = Node::from_result("1 + 1", &run, 0);
        assert_eq!(node.expression(), None);
        assert!(!node.has_more());
    }

    #[test]
    fn watches_that_wait_or_failed_say_so() {
        assert_eq!(Node::pending("$a").label(), "$a = ...");
        assert_eq!(
            Node::failed("$a", "syntax error")
                .spans()
                .last()
                .map(|s| s.class),
            Some(SpanClass::Error)
        );
        assert_eq!(
            Node::failed("$a", "syntax error").label(),
            "$a = syntax error"
        );
        assert!(!Node::pending("$a").expandable());
    }

    #[test]
    fn children_arrive_in_every_list_that_shows_the_variable() {
        let child = |name: &str| Node::from_property(&property(name, "int", Some("1"), vec![], 0));
        let variable = |children| {
            let mut node = Node::from_property(&property("this", "object", None, vec![], 5));
            node.children = children;
            node
        };
        let mut variables = vec![variable(vec![])];
        let mut watches = vec![variable(vec![child("a")])];
        let first = [child("a"), child("b")];
        fill(&mut variables, "$this", 0, &first);
        fill(&mut watches, "$this", 0, &first);
        assert_eq!(variables[0].children.len(), 2);
        assert_eq!(watches[0].children.len(), 2, "the first page replaces");
        // A later page adds.
        fill(&mut variables, "$this", 1, &[child("c")]);
        assert_eq!(variables[0].children.len(), 3);
        assert!(variables[0].requested);
        // Another variable is left alone.
        fill(&mut variables, "$other", 0, &[]);
        assert_eq!(variables[0].children.len(), 3);
    }

    #[test]
    fn copy_value_gives_the_value_without_its_type() {
        let text = |p: Property| Node::from_property(&p).copy_text();
        assert_eq!(
            text(property("s", "string", Some("KB-100"), vec![], 0)),
            "KB-100"
        );
        assert_eq!(text(property("n", "int", Some("7"), vec![], 0)), "7");
        assert_eq!(text(property("b", "bool", Some("1"), vec![], 0)), "true");
        assert_eq!(text(property("c", "null", None, vec![], 0)), "null");
        assert_eq!(text(property("a", "array", None, vec![], 3)), "{array[3]}");
        assert_eq!(Node::failed("$a", "boom").copy_text(), "boom");
    }

    #[test]
    fn open_nodes_are_followed_by_their_children() {
        let child = property("limit", "int", Some("10"), vec![], 0);
        let mut nodes = vec![
            Node::from_property(&property("this", "object", None, vec![child], 1)),
            Node::from_property(&property("sku", "string", Some("x"), vec![], 0)),
        ];
        assert_eq!(rows(&nodes).len(), 2, "closed");
        nodes[0].expanded = true;
        let shown = rows(&nodes);
        assert_eq!(
            shown
                .iter()
                .map(|r| (r.depth, r.path.clone()))
                .collect::<Vec<_>>(),
            [(0, vec![0]), (1, vec![0, 0]), (0, vec![1]),]
        );
    }

    #[test]
    fn missing_pages_show_a_more_row() {
        let children = vec![property("a", "int", Some("1"), vec![], 0)];
        let mut nodes = vec![Node::from_property(&property(
            "big", "array", None, children, 40,
        ))];
        nodes[0].expanded = true;
        let shown = rows(&nodes);
        assert_eq!(shown.last().map(|r| &r.kind), Some(&RowKind::More));
        assert_eq!(nodes[0].next_page(), 1);
        // A full first page asks for the second.
        nodes[0].children = (0..PAGE_SIZE)
            .map(|i| Node::from_property(&property(&i.to_string(), "int", Some("0"), vec![], 0)))
            .collect();
        assert_eq!(nodes[0].next_page(), 1);
        nodes[0].children.push(Node::from_property(&property(
            "x",
            "int",
            Some("0"),
            vec![],
            0,
        )));
        assert_eq!(nodes[0].next_page(), 2);
    }

    #[test]
    fn nodes_are_found_by_expression_and_path() {
        let inner = property("limit", "int", Some("10"), vec![], 0);
        let mut nodes = vec![Node::from_property(&property(
            "this",
            "object",
            None,
            vec![inner],
            1,
        ))];
        assert_eq!(
            find(&mut nodes, "$limit").map(|n| n.name.clone()),
            Some("limit".to_owned())
        );
        assert_eq!(
            node_at(&mut nodes, &[0, 0]).map(|n| n.name.clone()),
            Some("limit".to_owned())
        );
        assert!(node_at(&mut nodes, &[1]).is_none());
        assert!(find(&mut nodes, "$nothing").is_none());
    }
}
