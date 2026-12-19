//! The layout of an entity relationship diagram: boxes for tables with their columns, lines for
//! foreign keys, and the same as an SVG image. UI independent; the view draws what is laid out here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::compare::SchemaSnapshot;
use crate::schema::KeyKind;

/// Width of a character of the text of a box, in diagram units.
const CHAR_WIDTH: f32 = 7.4;
/// The height of the line with the name of a table.
pub const HEADER_HEIGHT: f32 = 26.0;
/// The height of a line with a column.
pub const ROW_HEIGHT: f32 = 20.0;
/// The padding at the sides of a box.
const PADDING: f32 = 10.0;
/// The narrowest box.
const MIN_WIDTH: f32 = 150.0;
/// How many columns a box lists; the rest is `... n more`.
pub const MAX_ROWS: usize = 14;
/// The gap between boxes.
const GAP_X: f32 = 70.0;
const GAP_Y: f32 = 50.0;
/// The space around everything.
const MARGIN: f32 = 30.0;

/// One line of a box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxRow {
    /// The text: `name  type`, with `PK` and `FK` marks.
    pub text: String,
    /// Part of the primary key.
    pub primary: bool,
    /// Part of a foreign key.
    pub foreign: bool,
}

/// A table or view.
#[derive(Debug, Clone, PartialEq)]
pub struct TableBox {
    /// The name.
    pub name: String,
    /// Whether it is a view.
    pub view: bool,
    /// The columns that are listed.
    pub rows: Vec<BoxRow>,
    /// The position of the top left corner.
    pub x: f32,
    /// The position of the top left corner.
    pub y: f32,
    /// The width.
    pub width: f32,
    /// The height.
    pub height: f32,
}

impl TableBox {
    fn right(&self) -> f32 {
        self.x + self.width
    }

    #[cfg(test)]
    fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

/// A foreign key: from a column of a table to a table.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// The index of the box that has the key.
    pub from: usize,
    /// The index of the box it points to.
    pub to: usize,
    /// The columns, for a hint: `customer_id \u{2192} id`.
    pub label: String,
    /// The route, as corners from the key's column to the other table.
    pub points: Vec<(f32, f32)>,
}

/// The laid out diagram.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diagram {
    /// The boxes.
    pub boxes: Vec<TableBox>,
    /// The foreign keys.
    pub links: Vec<Link>,
    /// The size of everything with its margin.
    pub width: f32,
    /// The size of everything with its margin.
    pub height: f32,
}

/// A foreign key before the boxes are placed: from, to, the label and the row of the key column.
type RawLink = (usize, usize, String, usize);

fn text_width(text: &str) -> f32 {
    text.chars().count() as f32 * CHAR_WIDTH
}

/// The boxes (not yet placed) and the links of a schema, or of one table and its neighbours if
/// `focus` names a table.
fn collect(snapshot: &SchemaSnapshot, focus: Option<&str>) -> (Vec<TableBox>, Vec<RawLink>) {
    let names: Vec<&String> = snapshot.tables.keys().collect();
    let wanted: BTreeSet<&str> = match focus {
        None => names.iter().map(|name| name.as_str()).collect(),
        Some(focus) => {
            let mut set: BTreeSet<&str> = BTreeSet::new();
            set.insert(focus);
            for (name, table) in &snapshot.tables {
                for key in &table.details.keys {
                    if let KeyKind::Foreign { table: target, .. } = &key.kind {
                        if name == focus {
                            set.insert(target.as_str());
                        }
                        if target == focus {
                            set.insert(name.as_str());
                        }
                    }
                }
            }
            set
        }
    };
    let mut boxes = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, table) in &snapshot.tables {
        if !wanted.contains(name.as_str()) {
            continue;
        }
        let mut rows: Vec<BoxRow> = table
            .details
            .columns
            .iter()
            .take(MAX_ROWS)
            .map(|column| {
                let mut text = format!("{}  {}", column.name, column.data_type);
                if column.primary_key {
                    text.push_str("  PK");
                }
                if column.foreign_key {
                    text.push_str("  FK");
                }
                BoxRow {
                    text,
                    primary: column.primary_key,
                    foreign: column.foreign_key,
                }
            })
            .collect();
        let more = table.details.columns.len().saturating_sub(MAX_ROWS);
        if more > 0 {
            rows.push(BoxRow {
                text: format!("\u{2026} {more} more"),
                primary: false,
                foreign: false,
            });
        }
        let widest = rows
            .iter()
            .map(|row| text_width(&row.text))
            .fold(text_width(name), f32::max);
        index.insert(name.as_str(), boxes.len());
        boxes.push(TableBox {
            name: name.clone(),
            view: table.kind == crate::schema::TableKind::View,
            height: HEADER_HEIGHT + ROW_HEIGHT * rows.len() as f32 + 6.0,
            rows,
            x: 0.0,
            y: 0.0,
            width: (widest + 2.0 * PADDING).max(MIN_WIDTH),
        });
    }
    let mut links = Vec::new();
    for (name, table) in &snapshot.tables {
        let Some(&from) = index.get(name.as_str()) else {
            continue;
        };
        for key in &table.details.keys {
            if let KeyKind::Foreign {
                table: target,
                columns,
            } = &key.kind
                && let Some(&to) = index.get(target.as_str())
            {
                let first = key.columns.first().cloned().unwrap_or_default();
                let row = table
                    .details
                    .columns
                    .iter()
                    .position(|column| column.name == first)
                    .unwrap_or(0)
                    .min(MAX_ROWS);
                links.push((
                    from,
                    to,
                    format!("{} \u{2192} {}", key.columns.join(", "), columns.join(", ")),
                    row,
                ));
            }
        }
    }
    (boxes, links)
}

/// The order the boxes are placed in: connected tables next to each other, the most connected
/// first.
fn placement_order(count: usize, links: &[RawLink]) -> Vec<usize> {
    let mut neighbours: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    for (from, to, _, _) in links {
        if from != to {
            neighbours[*from].insert(*to);
            neighbours[*to].insert(*from);
        }
    }
    let mut seen = vec![false; count];
    let mut order = Vec::with_capacity(count);
    let mut starts: Vec<usize> = (0..count).collect();
    starts.sort_by_key(|&i| (std::cmp::Reverse(neighbours[i].len()), i));
    for start in starts {
        if seen[start] {
            continue;
        }
        let mut queue = VecDeque::from([start]);
        seen[start] = true;
        while let Some(current) = queue.pop_front() {
            order.push(current);
            let mut next: Vec<usize> = neighbours[current]
                .iter()
                .copied()
                .filter(|&other| !seen[other])
                .collect();
            next.sort_by_key(|&i| (std::cmp::Reverse(neighbours[i].len()), i));
            for other in next {
                seen[other] = true;
                queue.push_back(other);
            }
        }
    }
    order
}

/// Lays out the diagram of a schema, or of one table and the tables it is linked with.
#[must_use]
pub fn layout(snapshot: &SchemaSnapshot, focus: Option<&str>) -> Diagram {
    let (mut boxes, raw_links) = collect(snapshot, focus);
    if boxes.is_empty() {
        return Diagram::default();
    }
    let order = placement_order(boxes.len(), &raw_links);
    let columns = ((boxes.len() as f32).sqrt().ceil() as usize).max(1);
    // Fill the grid row by row in the order of the placement.
    let cells: Vec<Vec<usize>> = order.chunks(columns).map(<[usize]>::to_vec).collect();
    let mut column_width = vec![0.0_f32; columns];
    for row in &cells {
        for (at, &id) in row.iter().enumerate() {
            column_width[at] = column_width[at].max(boxes[id].width);
        }
    }
    let mut y = MARGIN;
    let mut right_edge = MARGIN;
    for row in &cells {
        let mut x = MARGIN;
        let mut tallest = 0.0_f32;
        for (at, &id) in row.iter().enumerate() {
            boxes[id].x = x;
            boxes[id].y = y;
            tallest = tallest.max(boxes[id].height);
            x += column_width[at] + GAP_X;
        }
        right_edge = right_edge.max(x - GAP_X);
        y += tallest + GAP_Y;
    }
    let links = raw_links
        .into_iter()
        .map(|(from, to, label, row)| Link {
            points: route(&boxes[from], &boxes[to], row),
            from,
            to,
            label,
        })
        .collect();
    Diagram {
        width: right_edge + MARGIN,
        height: y - GAP_Y + MARGIN,
        boxes,
        links,
    }
}

/// The corners of a line from the column `row` of `from` to the header of `to`. Out of the sides
/// that face each other; in the same column of the grid it leaves on the right and comes back.
fn route(from: &TableBox, to: &TableBox, row: usize) -> Vec<(f32, f32)> {
    let start_y = from.y + HEADER_HEIGHT + ROW_HEIGHT * (row as f32 + 0.5);
    let end_y = to.y + HEADER_HEIGHT / 2.0;
    if std::ptr::eq(from, to) || from.x == to.x && from.y == to.y {
        let x = from.right() + 20.0;
        return vec![
            (from.right(), start_y),
            (x, start_y),
            (x, end_y),
            (from.right(), end_y),
        ];
    }
    if from.right() + 1.0 < to.x {
        let middle = (from.right() + to.x) / 2.0;
        return vec![
            (from.right(), start_y),
            (middle, start_y),
            (middle, end_y),
            (to.x, end_y),
        ];
    }
    if to.right() + 1.0 < from.x {
        let middle = (to.right() + from.x) / 2.0;
        return vec![
            (from.x, start_y),
            (middle, start_y),
            (middle, end_y),
            (to.right(), end_y),
        ];
    }
    // Above or below each other: out to the right and back in.
    let x = from.right().max(to.right()) + 20.0;
    vec![
        (from.right(), start_y),
        (x, start_y),
        (x, end_y),
        (to.right(), end_y),
    ]
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The diagram as an SVG image.
#[must_use]
pub fn svg(diagram: &Diagram, title: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"monospace\" font-size=\"12\">\n",
        w = diagram.width.ceil(),
        h = diagram.height.ceil()
    ));
    out.push_str(&format!("<title>{}</title>\n", escape(title)));
    out.push_str("<defs><marker id=\"arrow\" markerWidth=\"10\" markerHeight=\"8\" refX=\"9\" refY=\"4\" orient=\"auto\"><path d=\"M0,0 L10,4 L0,8 z\" fill=\"#666\"/></marker></defs>\n");
    out.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n");
    for link in &diagram.links {
        let points: Vec<String> = link
            .points
            .iter()
            .map(|(x, y)| format!("{x:.0},{y:.0}"))
            .collect();
        out.push_str(&format!(
            "<polyline points=\"{}\" fill=\"none\" stroke=\"#666\" stroke-width=\"1.2\" marker-end=\"url(#arrow)\"><title>{}</title></polyline>\n",
            points.join(" "),
            escape(&link.label)
        ));
    }
    for table in &diagram.boxes {
        out.push_str(&format!(
            "<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"{:.0}\" fill=\"#fafafa\" stroke=\"#888\"/>\n",
            table.x, table.y, table.width, table.height
        ));
        out.push_str(&format!(
            "<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"{HEADER_HEIGHT}\" fill=\"{}\" stroke=\"#888\"/>\n",
            table.x,
            table.y,
            table.width,
            if table.view { "#e6dcf5" } else { "#dce8f8" }
        ));
        out.push_str(&format!(
            "<text x=\"{:.0}\" y=\"{:.0}\" font-weight=\"bold\">{}</text>\n",
            table.x + PADDING,
            table.y + 17.0,
            escape(&table.name)
        ));
        for (at, row) in table.rows.iter().enumerate() {
            out.push_str(&format!(
                "<text x=\"{:.0}\" y=\"{:.0}\"{}>{}</text>\n",
                table.x + PADDING,
                table.y + HEADER_HEIGHT + ROW_HEIGHT * (at as f32 + 0.5) + 4.0,
                if row.primary {
                    " font-weight=\"bold\""
                } else {
                    ""
                },
                escape(&row.text)
            ));
        }
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use crate::compare::TableSnapshot;
    use crate::schema::{Column, Key, TableDetails, TableKind};

    fn column(name: &str, primary: bool, foreign: bool) -> Column {
        Column {
            name: name.to_owned(),
            data_type: "int".to_owned(),
            nullable: false,
            default: None,
            primary_key: primary,
            foreign_key: foreign,
        }
    }

    fn table(columns: Vec<Column>, links: &[(&str, &str, &str)]) -> TableSnapshot {
        TableSnapshot {
            kind: TableKind::Table,
            details: TableDetails {
                columns,
                keys: links
                    .iter()
                    .map(|(column, table, target)| Key {
                        name: format!("fk_{column}"),
                        columns: vec![(*column).to_owned()],
                        kind: KeyKind::Foreign {
                            table: (*table).to_owned(),
                            columns: vec![(*target).to_owned()],
                        },
                    })
                    .collect(),
                indexes: Vec::new(),
            },
            ddl: String::new(),
        }
    }

    fn shop() -> SchemaSnapshot {
        let mut tables = BTreeMap::new();
        tables.insert(
            "customer".to_owned(),
            table(
                vec![column("id", true, false), column("email", false, false)],
                &[],
            ),
        );
        tables.insert(
            "orders".to_owned(),
            table(
                vec![
                    column("id", true, false),
                    column("customer_id", false, true),
                ],
                &[("customer_id", "customer", "id")],
            ),
        );
        tables.insert(
            "item".to_owned(),
            table(
                vec![column("id", true, false), column("order_id", false, true)],
                &[("order_id", "orders", "id")],
            ),
        );
        tables.insert(
            "lonely".to_owned(),
            table(vec![column("id", true, false)], &[]),
        );
        SchemaSnapshot {
            schema: "shop".to_owned(),
            kind: Kind::MariaDb,
            tables,
        }
    }

    fn overlaps(a: &TableBox, b: &TableBox) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn every_table_is_a_box_and_no_boxes_overlap() {
        let diagram = layout(&shop(), None);
        assert_eq!(diagram.boxes.len(), 4);
        for (i, a) in diagram.boxes.iter().enumerate() {
            for b in &diagram.boxes[i + 1..] {
                assert!(!overlaps(a, b), "{} and {}", a.name, b.name);
            }
            assert!(a.right() <= diagram.width && a.bottom() <= diagram.height);
        }
        // The columns are listed with their marks.
        let orders = diagram.boxes.iter().find(|b| b.name == "orders").unwrap();
        assert_eq!(orders.rows[0].text, "id  int  PK");
        assert_eq!(orders.rows[1].text, "customer_id  int  FK");
    }

    #[test]
    fn foreign_keys_are_lines_from_the_key_to_the_table_it_points_to() {
        let diagram = layout(&shop(), None);
        assert_eq!(diagram.links.len(), 2);
        let name = |i: usize| diagram.boxes[i].name.as_str();
        let pairs: Vec<(&str, &str)> = diagram
            .links
            .iter()
            .map(|link| (name(link.from), name(link.to)))
            .collect();
        assert!(pairs.contains(&("orders", "customer")));
        assert!(pairs.contains(&("item", "orders")));
        for link in &diagram.links {
            assert!(link.points.len() >= 2);
            // The line starts on the edge of its box and ends on the edge of the other.
            let (from, to) = (&diagram.boxes[link.from], &diagram.boxes[link.to]);
            let first = link.points[0];
            let last = *link.points.last().unwrap();
            assert!(first.0 == from.x || first.0 == from.right());
            assert!(last.0 == to.x || last.0 == to.right());
            assert!(link.label.contains('\u{2192}'));
        }
    }

    #[test]
    fn connected_tables_are_placed_next_to_each_other() {
        let diagram = layout(&shop(), None);
        let position = |name: &str| {
            diagram
                .boxes
                .iter()
                .position(|b| b.name == name)
                .map(|i| (diagram.boxes[i].x, diagram.boxes[i].y))
                .unwrap()
        };
        // The chain customer - orders - item comes first, the table without links last.
        let lonely = position("lonely");
        for name in ["customer", "orders", "item"] {
            let (x, y) = position(name);
            assert!(y < lonely.1 || (y == lonely.1 && x < lonely.0), "{name}");
        }
    }

    #[test]
    fn a_focus_keeps_the_table_and_its_neighbours() {
        let diagram = layout(&shop(), Some("orders"));
        let names: BTreeSet<&str> = diagram.boxes.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, BTreeSet::from(["customer", "item", "orders"]));
        assert_eq!(diagram.links.len(), 2);
        assert!(
            layout(
                &SchemaSnapshot {
                    tables: BTreeMap::new(),
                    ..shop()
                },
                None
            )
            .boxes
            .is_empty()
        );
    }

    #[test]
    fn a_long_table_lists_some_columns_and_says_how_many_more() {
        let mut tables = BTreeMap::new();
        let columns: Vec<Column> = (0..20)
            .map(|i| column(&format!("c{i}"), i == 0, false))
            .collect();
        tables.insert("wide".to_owned(), table(columns, &[]));
        let snapshot = SchemaSnapshot {
            schema: "s".to_owned(),
            kind: Kind::MySql,
            tables,
        };
        let diagram = layout(&snapshot, None);
        assert_eq!(diagram.boxes[0].rows.len(), MAX_ROWS + 1);
        assert_eq!(diagram.boxes[0].rows[MAX_ROWS].text, "\u{2026} 6 more");
    }

    #[test]
    fn the_svg_has_the_boxes_the_lines_and_escaped_names() {
        let mut snapshot = shop();
        let weird = snapshot.tables.remove("lonely").unwrap();
        snapshot.tables.insert("a<b&c".to_owned(), weird);
        let image = svg(&layout(&snapshot, None), "shop & more");
        assert!(image.starts_with("<svg "));
        assert!(image.contains("<title>shop &amp; more</title>"));
        assert!(image.contains("a&lt;b&amp;c"));
        assert_eq!(image.matches("<polyline").count(), 2);
        assert!(image.trim_end().ends_with("</svg>"));
    }

    #[test]
    fn a_table_pointing_at_itself_loops_on_its_right_side() {
        let mut tables = BTreeMap::new();
        tables.insert(
            "node".to_owned(),
            table(
                vec![column("id", true, false), column("parent_id", false, true)],
                &[("parent_id", "node", "id")],
            ),
        );
        let snapshot = SchemaSnapshot {
            schema: "s".to_owned(),
            kind: Kind::MySql,
            tables,
        };
        let diagram = layout(&snapshot, None);
        let link = &diagram.links[0];
        assert_eq!((link.from, link.to), (0, 0));
        assert_eq!(link.points.len(), 4);
        assert!(link.points[1].0 > diagram.boxes[0].right());
    }
}
