//! Draws the commit graph of one row of the `Log` tab.

use gpui_kit::gpui::{
    AnyElement, BorderStyle, Bounds, IntoElement, PathBuilder, Pixels, Rgba, Styled, canvas, point,
    px, quad, rgb, size,
};
use phpr_vcs::GraphRow;

/// The width of one lane.
const LANE_WIDTH: f32 = 14.0;
/// The most lanes that are drawn; commits further right are drawn in the last lane.
pub(crate) const MAX_LANES: usize = 10;
/// The width of the lines.
const LINE_WIDTH: f32 = 1.5;
/// The diameter of the dot of a commit.
const DOT: f32 = 8.0;

/// The colors of the lanes, in the order they are given out.
const PALETTE: [u32; 8] = [
    0x3592C4, 0xE8A33D, 0x5FAD65, 0xC678DD, 0xD25252, 0x2AA198, 0xBBB529, 0x8C8CC0,
];

fn lane_color(index: usize) -> Rgba {
    rgb(PALETTE[index % PALETTE.len()])
}

/// The width of a graph with `lanes` lanes.
pub(crate) fn width(lanes: usize) -> f32 {
    lanes.clamp(1, MAX_LANES) as f32 * LANE_WIDTH + 4.0
}

/// The graph of one row. `background` is the color behind the dot of the checked out commit; a
/// commit that is not an ancestor of `HEAD` is drawn faint. `height` is the height of the row.
pub(crate) fn cell(
    row: &GraphRow,
    lanes: usize,
    height: f32,
    background: Rgba,
    is_head: bool,
) -> AnyElement {
    let row = row.clone();
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window, _| {
            let alpha = if row.reachable { 1.0 } else { 0.35 };
            let tint = |index: usize| Rgba {
                a: alpha,
                ..lane_color(index)
            };
            let last = MAX_LANES - 1;
            let x =
                |lane: usize| bounds.left() + px(2.0 + (lane.min(last) as f32 + 0.5) * LANE_WIDTH);
            let (top, middle, bottom) = (
                bounds.top(),
                bounds.top() + px(height / 2.0),
                bounds.top() + px(height),
            );
            let mut line = |from: (Pixels, Pixels), to: (Pixels, Pixels), color: Rgba| {
                let mut path = PathBuilder::stroke(px(LINE_WIDTH));
                path.move_to(point(from.0, from.1));
                if from.0 == to.0 {
                    path.line_to(point(to.0, to.1));
                } else {
                    // A bend: down first, then over, as the lanes of a graph look.
                    let half = (from.1 + to.1) / 2.0;
                    path.cubic_bezier_to(point(to.0, to.1), point(from.0, half), point(to.0, half));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            let node = x(row.node);
            for (lane, above) in row.above.iter().enumerate() {
                let Some(color) = above else { continue };
                if row.joining.contains(&lane) {
                    line((x(lane), top), (node, middle), tint(*color));
                } else if row.below.get(lane).is_some_and(Option::is_some) {
                    line((x(lane), top), (x(lane), bottom), tint(*color));
                }
            }
            for &lane in &row.forking {
                let color = row.below.get(lane).copied().flatten().unwrap_or(row.color);
                line((node, middle), (x(lane), bottom), tint(color));
            }
            let dot = |diameter: f32, color: Rgba| {
                quad(
                    Bounds::new(
                        point(node - px(diameter / 2.0), middle - px(diameter / 2.0)),
                        size(px(diameter), px(diameter)),
                    ),
                    px(diameter / 2.0),
                    color,
                    0.0,
                    color,
                    BorderStyle::default(),
                )
            };
            window.paint_quad(dot(DOT, tint(row.color)));
            if is_head {
                // The checked out commit is a ring.
                window.paint_quad(dot(DOT - 4.0, background));
            }
        },
    )
    .w(px(width(lanes)))
    .h(px(height))
    .flex_none()
    .into_any_element()
}
