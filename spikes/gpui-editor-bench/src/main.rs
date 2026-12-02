//! Throwaway GPUI editor benchmark (ticket #11).
//!
//! Usage: `gpui-editor-bench <builtin|custom> <1|10|50|line> <open|scroll|type|interactive>`
//!
//! Prints one JSON line with the measurements and exits (except for `interactive`, which keeps
//! the window open for manual IME/HiDPI/accessibility checks).
//!
//! - `builtin`: the `gpui-component` code editor (`EditorState` + `Editor`).
//! - `custom`: a virtualized `uniform_list` over a `phpr_editor::Document` with highlight spans
//!   from `phpr_syntax::PhpSyntax`, queried per visible line on every frame.

use std::ops::Range;
use std::time::Instant;

use gpui_kit::component::input::{Editor, EditorState, Position as LspPosition};
use gpui_kit::gpui::*;
#[cfg(feature = "custom")]
use phpr_editor::{Document, Selections};
#[cfg(feature = "custom")]
use phpr_syntax::{PhpSyntax, SyntaxTheme, TextEdit};

const MB: usize = 1024 * 1024;
const LINE_HEIGHT: f32 = 20.0;
const SCROLL_FRAMES: usize = 400;
const SCROLL_LINES_PER_FRAME: usize = 3;
const TYPE_ITERATIONS: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Builtin,
    #[cfg(feature = "custom")]
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Open,
    Scroll,
    Type,
    Interactive,
}

fn generate_php(bytes: usize) -> String {
    let mut text = String::with_capacity(bytes + 1024);
    text.push_str("<?php\nnamespace App\\Generated;\n\n");
    let mut i = 0_usize;
    while text.len() < bytes {
        text.push_str(&format!(
            "/**\n * Service number {i}.\n * @param int $a\n */\nfinal class Service{i} extends Base\n{{\n    private const LIMIT = {i};\n    private array $items = [];\n\n    public function handle(int $a, string $b = \"x{i}\"): int\n    {{\n        // compute\n        $total = $a + self::LIMIT * {i};\n        foreach ($this->items as $key => $value) {{\n            $total += strlen($b) + $key;\n        }}\n        return $total;\n    }}\n}}\n\n"
        ));
        i += 1;
    }
    text
}

/// One 1 MB line of PHP.
fn generate_single_line() -> String {
    let mut text = String::with_capacity(MB + 64);
    text.push_str("<?php $a = [");
    let mut i = 0_usize;
    while text.len() < MB {
        text.push_str(&format!("\"item{i}\", "));
        i += 1;
    }
    text.push_str("];");
    text
}

fn rss_mb() -> f64 {
    use sysinfo::{ProcessesToUpdate, System};
    let Ok(pid) = sysinfo::get_current_pid() else {
        return -1.0;
    };
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]));
    system
        .process(pid)
        .map_or(-1.0, |p| p.memory() as f64 / MB as f64)
}

#[derive(Default)]
struct Stats(Vec<f64>);

impl Stats {
    fn push(&mut self, ms: f64) {
        self.0.push(ms);
    }

    fn json(&self) -> String {
        if self.0.is_empty() {
            return "null".to_owned();
        }
        let mut v = self.0.clone();
        v.sort_by(f64::total_cmp);
        let pick = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        format!(
            "{{\"n\":{},\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3},\"mean\":{:.3}}}",
            v.len(),
            pick(0.5),
            pick(0.95),
            pick(0.99),
            v[v.len() - 1],
            mean
        )
    }
}

enum Inner {
    Builtin {
        editor: Entity<EditorState>,
        lines: usize,
    },
    #[cfg(feature = "custom")]
    Custom(Box<CustomEditor>),
}

#[cfg(feature = "custom")]
struct CustomEditor {
    document: Document,
    syntax: PhpSyntax,
    /// Byte offset of the start of every line (the text only contains `\n` line breaks).
    line_starts: Vec<usize>,
    scroll: UniformListScrollHandle,
    theme: SyntaxTheme,
    /// Byte column of the typing caret on `type_line` (typing scenario).
    typed_bytes: usize,
    type_line: usize,
}

struct Bench {
    inner: Inner,
    scenario: Scenario,
    label: String,
    started: Instant,
    open_sync_ms: f64,
    open_ms: Option<f64>,
    last_frame: Option<Instant>,
    frame_ms: Stats,
    step: usize,
    type_sync_ms: Stats,
    type_syntax_ms: Stats,
    type_frame_ms: Stats,
    edit_started: Option<Instant>,
    scale: f32,
}

#[cfg(feature = "custom")]
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(
        text.bytes()
            .enumerate()
            .filter(|&(_, b)| b == b'\n')
            .map(|(i, _)| i + 1),
    );
    starts
}

impl Bench {
    fn new(
        variant: Variant,
        text: String,
        scenario: Scenario,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let started = Instant::now();
        let inner = match variant {
            Variant::Builtin => {
                let lines = text.bytes().filter(|&b| b == b'\n').count() + 1;
                let editor = cx.new(|cx| EditorState::new(window, cx).language("php"));
                editor.update(cx, |state, cx| state.set_value(text, window, cx));
                Inner::Builtin { editor, lines }
            }
            #[cfg(feature = "custom")]
            Variant::Custom => {
                let starts = line_starts(&text);
                let mut syntax = PhpSyntax::new().expect("php grammar");
                let document = Document::from_text(&text);
                syntax.set_text(text).expect("parse");
                Inner::Custom(Box::new(CustomEditor {
                    document,
                    syntax,
                    line_starts: starts,
                    scroll: UniformListScrollHandle::new(),
                    theme: SyntaxTheme::darcula(),
                    typed_bytes: 0,
                    type_line: 0,
                }))
            }
        };
        let open_sync_ms = started.elapsed().as_secs_f64() * 1000.0;
        let this = Self {
            inner,
            scenario,
            label,
            started,
            open_sync_ms,
            open_ms: None,
            last_frame: None,
            frame_ms: Stats::default(),
            step: 0,
            type_sync_ms: Stats::default(),
            type_syntax_ms: Stats::default(),
            type_frame_ms: Stats::default(),
            edit_started: None,
            scale: window.scale_factor(),
        };
        this.schedule(window, cx);
        this
    }

    fn schedule(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity();
        window.on_next_frame(move |window, cx| {
            entity.update(cx, |this, cx| this.tick(window, cx));
        });
        cx.notify();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.open_ms.is_none() {
            // First frame callback after the content was handed to the view.
            self.open_ms = Some(self.started.elapsed().as_secs_f64() * 1000.0);
            self.prepare_scenario(window, cx);
            self.last_frame = Some(now);
            self.schedule(window, cx);
            return;
        }

        match self.scenario {
            Scenario::Interactive => return,
            Scenario::Open => return self.finish(cx),
            Scenario::Scroll => {
                if let Some(last) = self.last_frame {
                    self.frame_ms
                        .push(now.duration_since(last).as_secs_f64() * 1000.0);
                }
                self.last_frame = Some(now);
                if self.step >= SCROLL_FRAMES {
                    return self.finish(cx);
                }
                self.scroll_step(window, cx);
            }
            Scenario::Type => {
                if let Some(started) = self.edit_started.take() {
                    self.type_frame_ms
                        .push(started.elapsed().as_secs_f64() * 1000.0);
                }
                if self.step >= TYPE_ITERATIONS {
                    return self.finish(cx);
                }
                self.type_once(window, cx);
            }
        }
        self.step += 1;
        self.schedule(window, cx);
    }

    fn prepare_scenario(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (&mut self.inner, self.scenario) {
            (Inner::Builtin { editor, lines }, Scenario::Type) => {
                let line = (*lines / 2) as u32;
                editor.update(cx, |state, cx| {
                    state.set_cursor_position(LspPosition::new(line, 0), window, cx);
                });
            }
            #[cfg(feature = "custom")]
            (Inner::Custom(custom), Scenario::Type) => {
                let line = custom.line_starts.len() / 2;
                custom.type_line = line;
                if let Ok(offset) = custom.document.buffer().line_start(line) {
                    custom.document.set_selections(Selections::caret(offset));
                }
            }
            _ => {}
        }
    }

    fn scroll_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.step * SCROLL_LINES_PER_FRAME;
        match &mut self.inner {
            Inner::Builtin { editor, lines } => {
                let line = target.min(lines.saturating_sub(1)) as u32;
                editor.update(cx, |state, cx| {
                    state.set_cursor_position(LspPosition::new(line, 0), window, cx);
                });
            }
            #[cfg(feature = "custom")]
            Inner::Custom(custom) => {
                let line = target.min(custom.line_starts.len().saturating_sub(1));
                custom
                    .scroll
                    .scroll_to_item_strict(line, ScrollStrategy::Top);
                cx.notify();
            }
        }
    }

    fn type_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = Instant::now();
        match &mut self.inner {
            Inner::Builtin { editor, .. } => {
                editor.update(cx, |state, cx| state.insert("x", window, cx));
                self.type_sync_ms
                    .push(start.elapsed().as_secs_f64() * 1000.0);
            }
            #[cfg(feature = "custom")]
            Inner::Custom(custom) => {
                let byte = custom.line_starts[custom.type_line] + custom.typed_bytes;
                let _ = custom.document.insert_text("x");
                self.type_sync_ms
                    .push(start.elapsed().as_secs_f64() * 1000.0);

                let syntax_start = Instant::now();
                let _ = custom.syntax.edit(&TextEdit {
                    start: byte,
                    end: byte,
                    new_text: "x".to_owned(),
                });
                for s in custom.line_starts.iter_mut().skip(custom.type_line + 1) {
                    *s += 1;
                }
                custom.typed_bytes += 1;
                self.type_syntax_ms
                    .push(syntax_start.elapsed().as_secs_f64() * 1000.0);
                cx.notify();
            }
        }
        self.edit_started = Some(start);
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let (lines, bytes) = match &self.inner {
            Inner::Builtin { lines, .. } => (*lines, 0),
            #[cfg(feature = "custom")]
            Inner::Custom(c) => (c.line_starts.len(), c.syntax.text().len()),
        };
        println!(
            "{{\"case\":\"{}\",\"scale\":{:.2},\"lines\":{},\"bytes\":{},\"open_sync_ms\":{:.1},\"open_first_frame_ms\":{:.1},\"rss_mb\":{:.0},\"frame_ms\":{},\"type_sync_ms\":{},\"type_syntax_ms\":{},\"type_frame_ms\":{}}}",
            self.label,
            self.scale,
            lines,
            bytes,
            self.open_sync_ms,
            self.open_ms.unwrap_or(-1.0),
            rss_mb(),
            self.frame_ms.json(),
            self.type_sync_ms.json(),
            self.type_syntax_ms.json(),
            self.type_frame_ms.json(),
        );
        cx.quit();
    }
}

impl Render for Bench {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.inner {
            Inner::Builtin { editor, .. } => div()
                .size_full()
                .child(Editor::new(editor).h_full())
                .into_any_element(),
            #[cfg(feature = "custom")]
            Inner::Custom(custom) => {
                let lines = custom.line_starts.len();
                div()
                    .size_full()
                    .bg(rgb(0x2b2b2b))
                    .text_color(rgb(0xa9b7c6))
                    .font_family("Consolas")
                    .text_size(px(13.0))
                    .child(
                        uniform_list(
                            "lines",
                            lines,
                            cx.processor(|this: &mut Self, range: Range<usize>, _window, _cx| {
                                let Inner::Custom(custom) = &this.inner else {
                                    return Vec::new();
                                };
                                range.map(|ix| custom.render_line(ix)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&custom.scroll)
                        .size_full(),
                    )
                    .into_any_element()
            }
        }
    }
}

#[cfg(feature = "custom")]
impl CustomEditor {
    fn render_line(&self, ix: usize) -> impl IntoElement + use<> {
        let start = self.line_starts[ix];
        let end = self
            .line_starts
            .get(ix + 1)
            .map_or(self.syntax.text().len(), |next| next - 1);
        let text: String = self.syntax.text().get(start..end).unwrap_or("").to_owned();
        let spans = self.syntax.highlights(start..end).unwrap_or_default();
        let highlights: Vec<(Range<usize>, HighlightStyle)> = spans
            .into_iter()
            .map(|span| {
                let style = self.theme.style(span.group);
                let rgba = rgb(style.foreground.to_hex());
                (
                    span.range.start - start..span.range.end - start,
                    HighlightStyle {
                        color: Some(rgba.into()),
                        font_weight: style.bold.then_some(FontWeight::BOLD),
                        font_style: style.italic.then_some(FontStyle::Italic),
                        ..HighlightStyle::default()
                    },
                )
            })
            .collect();
        div()
            .flex()
            .h(px(LINE_HEIGHT))
            .whitespace_nowrap()
            .child(
                div()
                    .w(px(64.0))
                    .flex_none()
                    .text_color(rgb(0x606366))
                    .child(format!("{}", ix + 1)),
            )
            .child(StyledText::new(text).with_highlights(highlights))
    }
}

fn parse_args() -> (Variant, String, Scenario) {
    let args: Vec<String> = std::env::args().collect();
    let variant = match args.get(1).map(String::as_str) {
        #[cfg(feature = "custom")]
        Some("custom") => Variant::Custom,
        _ => Variant::Builtin,
    };
    let size = args.get(2).cloned().unwrap_or_else(|| "1".to_owned());
    let scenario = match args.get(3).map(String::as_str) {
        Some("scroll") => Scenario::Scroll,
        Some("type") => Scenario::Type,
        Some("interactive") => Scenario::Interactive,
        _ => Scenario::Open,
    };
    (variant, size, scenario)
}

fn main() {
    let (variant, size, scenario) = parse_args();
    let text = match size.as_str() {
        "line" => generate_single_line(),
        mb => generate_php(mb.parse::<usize>().unwrap_or(1) * MB),
    };
    let label = format!(
        "{}/{}mb/{}",
        if variant == Variant::Builtin {
            if cfg!(feature = "builtin-highlight") {
                "builtin-hl"
            } else {
                "builtin"
            }
        } else {
            "custom"
        },
        size,
        match scenario {
            Scenario::Open => "open",
            Scenario::Scroll => "scroll",
            Scenario::Type => "type",
            Scenario::Interactive => "interactive",
        }
    );

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            cx.new(|cx| Bench::new(variant, text, scenario, label, window, cx))
        })
        .expect("window");
    });
}
