//! The `Debug` tool window: the call stack on the left, the variables of the selected frame on
//! the right and the buttons that let the stopped script run on.

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    App, ClickEvent, Context, Div, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Rgba, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px, rgba,
};
use phpr_debug::Property;
use phpr_syntax::HighlightGroup;

use crate::icons::{SMALL_ICON_SIZE, icon};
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

    /// The node of an evaluation: named after the expression. Xdebug gives such a result no
    /// expression of its own, so its children cannot be asked for; only the ones that came with it
    /// are shown.
    pub(crate) fn from_result(expression: &str, property: &Property) -> Node {
        let mut node = Node::from_property(property);
        node.name = expression.to_owned();
        node.full_name = String::new();
        node.num_children = node.children.len();
        node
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
    watches: Vec<Watch>,
}

/// A watched expression and what it was worth at the last stop.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Watch {
    expression: String,
    value: Option<Result<Node, String>>,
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
        }
    }

    /// Replaces the watched expressions; their values are asked for again.
    pub(crate) fn set_watches(&mut self, expressions: Vec<String>, cx: &mut Context<Self>) {
        self.watches = expressions
            .into_iter()
            .map(|expression| Watch {
                expression,
                value: None,
            })
            .collect();
        cx.notify();
    }

    /// Takes the value of a watch (every watch of that expression).
    pub(crate) fn set_watch_value(
        &mut self,
        expression: &str,
        value: Result<&Property, String>,
        cx: &mut Context<Self>,
    ) {
        for watch in self
            .watches
            .iter_mut()
            .filter(|w| w.expression == expression)
        {
            watch.value = Some(match &value {
                Ok(property) => Ok(Node::from_result(expression, property)),
                Err(message) => Err(message.clone()),
            });
        }
        cx.notify();
    }

    /// The script stopped: show the stack with its innermost frame chosen.
    pub(crate) fn stopped(&mut self, frames: Vec<FrameRow>, cx: &mut Context<Self>) {
        self.frames = frames;
        self.selected = 0;
        self.variables.clear();
        self.connected = true;
        self.paused = true;
        cx.notify();
    }

    /// The script runs: the old stack and variables are no longer true.
    pub(crate) fn running(&mut self, cx: &mut Context<Self>) {
        self.paused = false;
        for watch in &mut self.watches {
            watch.value = None;
        }
        cx.notify();
    }

    /// The session ended.
    pub(crate) fn ended(&mut self, cx: &mut Context<Self>) {
        self.frames.clear();
        self.variables.clear();
        self.connected = false;
        self.paused = false;
        cx.notify();
    }

    /// Chooses a frame (also when the window did it).
    pub(crate) fn select_frame(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.frames.len() {
            self.selected = index;
            self.variables.clear();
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
                if let Some(node) = find(&mut self.variables, name) {
                    if page == 0 {
                        node.children = nodes.collect();
                    } else {
                        node.children.extend(nodes);
                    }
                    node.requested = true;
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
        let colors = self.colors;
        let variables = rows(&self.variables)
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let marker = if !row.expandable {
                    " "
                } else if row.expanded {
                    "\u{25BE}"
                } else {
                    "\u{25B8}"
                };
                let path = row.path.clone();
                let kind = row.kind.clone();
                div()
                    .id(SharedString::from(format!("debug-variable-{index}")))
                    .flex()
                    .flex_row()
                    .gap(px(4.0))
                    .pl(px(8.0 + 14.0 * row.depth as f32))
                    .min_h(px(20.0))
                    .whitespace_nowrap()
                    .child(
                        div()
                            .w(px(10.0))
                            .flex_none()
                            .text_color(muted)
                            .child(marker),
                    )
                    .child(spans_element(&row.spans, &colors))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.click_row(level, &path, &kind, cx);
                    }))
            });
        let variables = div()
            .id("debug-variables")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .overflow_scroll()
            .py(px(4.0))
            .font_family("JetBrains Mono")
            .children(variables);

        let watch_rows = self.watches.iter().enumerate().map(|(index, watch)| {
            let shown = match &watch.value {
                None => vec![Span::new(
                    format!("{} = ...", watch.expression),
                    SpanClass::Muted,
                )],
                Some(Ok(node)) => node.spans(),
                Some(Err(message)) => vec![Span::new(
                    format!("{} = {message}", watch.expression),
                    SpanClass::Error,
                )],
            };
            div()
                .id(SharedString::from(format!("debug-watch-{index}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .pl(px(8.0))
                .pr(px(4.0))
                .min_h(px(20.0))
                .whitespace_nowrap()
                .child(spans_element(&shown, &colors))
                .child(
                    div()
                        .id(SharedString::from(format!("debug-unwatch-{index}")))
                        .px(px(4.0))
                        .text_color(muted)
                        .hover(move |style| style.text_color(normal))
                        .child("\u{00D7}")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                            cx.emit(DebugViewEvent::RemoveWatch(index));
                        })),
                )
        });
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

        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_row()
            .bg(color(editor.background))
            .text_color(normal)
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
            )
            .into_any_element()
    }
}

impl DebugView {
    /// A click on a variable opens or closes it; on `... more` loads the next page.
    fn click_row(&mut self, frame: u32, path: &[usize], kind: &RowKind, cx: &mut Context<Self>) {
        let Some(node) = node_at(&mut self.variables, path) else {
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
                cx.notify();
            }
            RowKind::Variable => {}
        }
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
        self.watches
            .iter()
            .map(|watch| match &watch.value {
                None => format!("{} = ...", watch.expression),
                Some(Ok(node)) => node.label(),
                Some(Err(message)) => format!("{} = {message}", watch.expression),
            })
            .collect()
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
