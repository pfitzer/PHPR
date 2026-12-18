//! The image viewer: an editor tab that shows an image file instead of text, as PhpStorm's
//! `Images` viewer does. The view stays an [`EditorView`] so that tabs, groups and the session
//! treat it like any other file; its text is empty and it is read-only.

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, Bounds, ClickEvent, Context, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, canvas, div, fill, img, point, px, size,
};

use super::EditorView;
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::media::{ImageInfo, Zoom};
use crate::theme::Color;

/// The size of a square of the transparency chessboard.
const CHESSBOARD_CELL: f32 = 8.0;
/// The most squares that are drawn; larger images get larger squares.
const CHESSBOARD_MAX_CELLS: f32 = 40_000.0;

/// What the viewer knows about the image it shows.
#[derive(Debug, Clone)]
pub(crate) struct ImageState {
    pub(crate) info: ImageInfo,
    pub(crate) zoom: Zoom,
    /// The size of the area the image is shown in, from the last drawing.
    pub(crate) available: Option<(f32, f32)>,
    /// The transparency chessboard under the image (`Images.ToggleTransparencyChessboard`).
    pub(crate) chessboard: bool,
}

impl ImageState {
    pub(crate) fn new(info: ImageInfo) -> ImageState {
        ImageState {
            info,
            zoom: Zoom::Fit,
            available: None,
            chessboard: false,
        }
    }

    /// The factor the image is drawn with.
    pub(crate) fn factor(&self) -> f32 {
        let (Some((width, _)), Some((available, _))) = (self.info.size, self.available) else {
            return 1.0;
        };
        self.zoom.factor(width as f32, available)
    }
}

impl EditorView {
    /// Whether this tab shows an image.
    #[cfg(test)]
    pub(crate) fn is_image(&self) -> bool {
        self.image.is_some()
    }

    /// The zoom of the image in percent, if this tab shows one.
    #[cfg(test)]
    pub(crate) fn image_zoom(&self) -> Option<Zoom> {
        self.image.as_ref().map(|image| image.zoom)
    }

    /// Reads the header of the file again, after it changed on disk.
    pub(crate) fn refresh_image(&mut self, cx: &mut Context<Self>) {
        if let (Some(image), Some(path)) = (&mut self.image, &self.path) {
            image.info = ImageInfo::read(path);
            cx.notify();
        }
    }

    /// The actions of the viewer. `Zoom In`, `Zoom Out` and `Actual Size` take the keys that the
    /// editor's `Expand Region`, `Collapse Region` and `Comment` have: an image has neither.
    pub(crate) fn perform_image(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        let Some(image) = &mut self.image else {
            return false;
        };
        let current = image.factor();
        match action {
            "ExpandRegion" | "Images.Editor.ZoomIn" => image.zoom = image.zoom.zoomed_in(current),
            "CollapseRegion" | "Images.Editor.ZoomOut" => {
                image.zoom = image.zoom.zoomed_out(current);
            }
            "CommentByLineComment" | "Images.Editor.ActualSize" => {
                image.zoom = Zoom::Factor(1.0);
            }
            "Images.Editor.FitZoomToWindow" => image.zoom = Zoom::Fit,
            "Images.ToggleTransparencyChessboard" => image.chessboard = !image.chessboard,
            _ => return false,
        }
        cx.notify();
        true
    }

    /// What a binary file shows instead of its bytes.
    pub(crate) fn binary_view(&self) -> AnyElement {
        let bytes = self
            .path
            .as_deref()
            .and_then(|path| std::fs::metadata(path).ok())
            .map_or(0, |metadata| metadata.len());
        div()
            .id("binary-file")
            .size_full()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .bg(color(self.theme.editor.background))
            .text_color(color(self.theme.ui.menu_disabled_foreground))
            .child(div().child(SharedString::from(self.file_name())))
            .child(SharedString::from(format!(
                "Binary file ({}): it cannot be shown as text.",
                crate::media::file_size(bytes)
            )))
            .into_any_element()
    }

    /// The toolbar and the image.
    pub(crate) fn image_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.image.clone() else {
            return div().into_any_element();
        };
        let ui_text = color(self.theme.editor.foreground);
        let muted = color(self.theme.ui.menu_disabled_foreground);
        let hover = color(self.theme.ui.hover_background);
        let name = self.file_name();
        let button = |id: &'static str, content: AnyElement, action: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(24.0))
                .h(px(24.0))
                .px(px(4.0))
                .rounded(px(4.0))
                .hover(move |style| style.bg(hover))
                .child(content)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.perform_image(action, cx);
                }))
        };
        let glyph = |name: IconName| icon(name, SMALL_ICON_SIZE, ui_text).into_any_element();
        let toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .h(px(32.0))
            .px(px(8.0))
            .flex_none()
            .border_b_1()
            .border_color(color(self.theme.ui.border))
            .child(button(
                "image-chessboard",
                glyph(IconName::Grid2x2),
                "Images.ToggleTransparencyChessboard",
            ))
            .child(button(
                "image-zoom-in",
                glyph(IconName::ZoomIn),
                "Images.Editor.ZoomIn",
            ))
            .child(button(
                "image-zoom-out",
                glyph(IconName::ZoomOut),
                "Images.Editor.ZoomOut",
            ))
            .child(button(
                "image-actual-size",
                div().child("1:1").into_any_element(),
                "Images.Editor.ActualSize",
            ))
            .child(button(
                "image-fit",
                glyph(IconName::Scan),
                "Images.Editor.FitZoomToWindow",
            ))
            .child(div().flex_1())
            .child(
                div()
                    .text_color(muted)
                    .child(SharedString::from(state.info.text())),
            );
        let area = self.image_area(&state, window, cx);
        div()
            .id("image-viewer")
            .size_full()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .bg(color(self.theme.editor.background))
            .text_color(ui_text)
            .aria_label(format!("Image {name}"))
            .child(toolbar)
            .child(area)
            .into_any_element()
    }

    /// The scrollable area with the image in it.
    fn image_area(
        &mut self,
        state: &ImageState,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(path) = self.path.clone() else {
            return div().into_any_element();
        };
        let area = div()
            .id("image-area")
            .flex_1()
            .min_h(px(0.0))
            .overflow_scroll()
            // Ctrl and the wheel zoom, as in PhpStorm (`ide.images.wheel.zooming`).
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                if event.modifiers.control || event.modifiers.platform {
                    let up = f32::from(event.delta.pixel_delta(px(16.0)).y) > 0.0;
                    let action = if up {
                        "Images.Editor.ZoomIn"
                    } else {
                        "Images.Editor.ZoomOut"
                    };
                    this.perform_image(action, cx);
                    cx.stop_propagation();
                }
            }));
        let Some((width, height)) = state.info.size else {
            return area
                .p(px(16.0))
                .child("Image not loaded. Try to open it externally to fix format problem.")
                .into_any_element();
        };
        let (natural_w, natural_h) = (width as f32, height as f32);
        let view = cx.entity();
        // The size of the area is taken from the last drawing, for `Fit` and the zoom steps.
        let measure = canvas(
            move |bounds, _window, cx| {
                let available = (
                    f32::from(bounds.size.width) - 2.0 * IMAGE_MARGIN,
                    f32::from(bounds.size.height) - 2.0 * IMAGE_MARGIN,
                );
                view.update(cx, |view, cx| {
                    if let Some(image) = &mut view.image
                        && image.available.is_none_or(|old| {
                            (old.0 - available.0).abs() > 0.5 || (old.1 - available.1).abs() > 0.5
                        })
                    {
                        image.available = Some(available);
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // `Fit` uses both sides, so that a tall image is not larger than the area.
        let factor = match (state.zoom, state.available) {
            (Zoom::Fit, Some((available_w, available_h))) => {
                let by_width = Zoom::Fit.factor(natural_w, available_w);
                let by_height = Zoom::Fit.factor(natural_h, available_h);
                by_width.min(by_height)
            }
            (zoom, available) => zoom.factor(natural_w, available.map_or(natural_w, |a| a.0)),
        };
        let (shown_w, shown_h) = ((natural_w * factor).max(1.0), (natural_h * factor).max(1.0));
        let picture = img(path)
            .object_fit(ObjectFit::Fill)
            .w(px(shown_w))
            .h(px(shown_h));
        let mut frame = div().relative().flex_none().w(px(shown_w)).h(px(shown_h));
        // The chessboard goes first, so that the image is drawn over it.
        if state.chessboard {
            frame = frame.child(self.chessboard(shown_w, shown_h));
        }
        frame = frame.child(picture);
        // The image is centered while it is smaller than the area and scrolls when it is larger.
        let content = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .min_w_full()
            .min_h_full()
            .p(px(IMAGE_MARGIN))
            .child(frame);
        area.relative()
            .child(measure)
            .child(content)
            .into_any_element()
    }

    /// The squares of the transparency chessboard, drawn under the image.
    fn chessboard(&self, width: f32, height: f32) -> impl IntoElement {
        let dark = color(Color::rgb(0x0099_9999));
        let light = color(Color::rgb(0x00CC_CCCC));
        let mut cell = CHESSBOARD_CELL;
        while (width / cell).ceil() * (height / cell).ceil() > CHESSBOARD_MAX_CELLS {
            cell *= 2.0;
        }
        canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, (), window, _cx| {
                window.paint_quad(fill(bounds, light));
                let columns = (width / cell).ceil() as usize;
                let rows = (height / cell).ceil() as usize;
                for row in 0..rows {
                    for column in (row % 2..columns).step_by(2) {
                        let origin = point(
                            bounds.left() + px(column as f32 * cell),
                            bounds.top() + px(row as f32 * cell),
                        );
                        let w = (width - column as f32 * cell).min(cell);
                        let h = (height - row as f32 * cell).min(cell);
                        window.paint_quad(fill(Bounds::new(origin, size(px(w), px(h))), dark));
                    }
                }
            },
        )
        .absolute()
        .size_full()
    }
}

/// The free space around the image.
const IMAGE_MARGIN: f32 = 12.0;

fn color(color: Color) -> gpui_kit::gpui::Rgba {
    crate::window::color(color)
}
