//! One table for all three tabs: columns, and rows of pre-formatted cells.
//!
//! The rows are built from the portfolio each time it changes; the table only
//! draws them, virtualised, so an account with hundreds of positions scrolls
//! as easily as one with four.
//!
//! A column may be sortable: its header then carries the table's sort
//! control, which cycles largest first, smallest first, and back to the
//! order the rows were given in. Each row carries a key per column for this,
//! so sorting is by the figure, not by its formatted text. The sort is kept
//! when the rows are replaced.

use std::cmp::Ordering;
use std::rc::Rc;

use galata_desk_core::rust_decimal::Decimal;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableEvent, TableState};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, ElementId, Entity, Hsla, SharedString, Window, div, px};

use crate::theme::{MONO, Palette};

/// How a piece of a cell is coloured.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Text,
    Muted,
    Gain,
    Loss,
    /// A small tag: a builder dex's name, a wallet, an order flag.
    Tag,
}

impl Tone {
    /// The tone of a signed amount.
    pub fn signed(sign: i32) -> Tone {
        match sign {
            s if s > 0 => Tone::Gain,
            s if s < 0 => Tone::Loss,
            _ => Tone::Text,
        }
    }

    pub(crate) fn color(self) -> Hsla {
        match self {
            Tone::Text => Palette::text(),
            Tone::Muted | Tone::Tag => Palette::muted(),
            Tone::Gain => Palette::gain(),
            Tone::Loss => Palette::loss(),
        }
    }
}

/// What an icon button in a row shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Pencil,
    Cross,
    /// A word in place of an icon: `Limit`, `Market`.
    Word(&'static str),
}

/// A button in a row. An icon has no text, so `name` is what it is called:
/// shown on hover and read by assistive technology. A word button shows its
/// word and is still called by `name`.
#[derive(Clone)]
pub struct RowButton {
    /// What the button does; with `key` it identifies the press.
    pub id: &'static str,
    /// Which row's thing it acts on.
    pub key: u64,
    pub glyph: Glyph,
    pub name: SharedString,
    pub disabled: bool,
    /// Its action is under way: it shows a spinner in place of its glyph.
    pub busy: bool,
}

/// What a press of a row's button is reported to.
pub type OnPress = Rc<dyn Fn(&'static str, u64, &mut Window, &mut App)>;

/// One cell: one or more pieces of text, each with its own tone, or a row's
/// buttons.
#[derive(Clone, Default)]
pub struct Cell {
    parts: Vec<(SharedString, Tone)>,
    buttons: Vec<RowButton>,
    /// A row's first cell whose words run on over the blank cells after it.
    spans: bool,
}

impl Cell {
    pub fn new(text: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            parts: vec![(text.into(), tone)],
            buttons: Vec::new(),
            spans: false,
        }
    }

    /// A cell of icon buttons.
    pub fn buttons(buttons: Vec<RowButton>) -> Self {
        Self {
            parts: Vec::new(),
            buttons,
            spans: false,
        }
    }

    pub fn text(text: impl Into<SharedString>) -> Self {
        Self::new(text, Tone::Text)
    }

    pub fn muted(text: impl Into<SharedString>) -> Self {
        Self::new(text, Tone::Muted)
    }

    /// Add another piece after the first.
    pub fn and(mut self, text: impl Into<SharedString>, tone: Tone) -> Self {
        self.parts.push((text.into(), tone));
        self
    }

    /// Let the words run on over the blank cells after this one, up to the
    /// first that is not blank or is pinned: a heading of the rows below it.
    /// For a row's first cell.
    pub fn spanning(mut self) -> Self {
        self.spans = true;
        self
    }

    fn is_blank(&self) -> bool {
        self.parts.is_empty() && self.buttons.is_empty()
    }

    /// Buttons after the cell's text: a value with its edit control.
    pub fn with_buttons(mut self, buttons: Vec<RowButton>) -> Self {
        self.buttons = buttons;
        self
    }

    /// The cell's buttons, for tests.
    #[cfg(test)]
    pub fn row_buttons(&self) -> &[RowButton] {
        &self.buttons
    }

    pub fn plain(&self) -> String {
        self.parts
            .iter()
            .map(|(t, _)| t.as_ref())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// What a row is sorted by in one column.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Num(Decimal),
    /// Compared without regard to case.
    Text(String),
    /// No value, as a liquidation price the venue does not give: always
    /// listed last, whichever way the column is sorted.
    Missing,
}

impl Key {
    pub fn num(value: Option<Decimal>) -> Key {
        value.map_or(Key::Missing, Key::Num)
    }

    fn cmp(&self, other: &Key) -> Ordering {
        match (self, other) {
            (Key::Num(a), Key::Num(b)) => a.cmp(b),
            (Key::Text(a), Key::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
            _ => Ordering::Equal,
        }
    }
}

/// How two rows' keys order under a sort; missing values go last.
fn compare(a: Option<&Key>, b: Option<&Key>, sort: ColumnSort) -> Ordering {
    let present = |k: Option<&Key>| k.filter(|k| **k != Key::Missing).cloned();
    match (present(a), present(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => match sort {
            ColumnSort::Descending => a.cmp(&b).reverse(),
            _ => a.cmp(&b),
        },
    }
}

/// A column: its heading, width, and whether it holds numbers.
#[derive(Clone)]
pub struct Col {
    pub name: &'static str,
    pub width: f32,
    /// Numbers are right-aligned and monospaced so digits line up.
    pub numeric: bool,
    /// Kept at the right edge while the rest scrolls sideways: a row's
    /// controls stay in view however narrow the window.
    pub pinned: bool,
    /// Its header offers to sort the rows by it.
    pub sortable: bool,
}

impl Col {
    pub const fn text(name: &'static str, width: f32) -> Self {
        Self {
            name,
            width,
            numeric: false,
            pinned: false,
            sortable: false,
        }
    }

    pub const fn number(name: &'static str, width: f32) -> Self {
        Self {
            name,
            width,
            numeric: true,
            pinned: false,
            sortable: false,
        }
    }

    /// Keep this column at the right edge. Only the last columns may be.
    pub const fn pinned(mut self) -> Self {
        self.pinned = true;
        self
    }

    /// Let the rows be sorted by this column.
    pub const fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }
}

pub struct Grid {
    cols: Vec<Col>,
    rows: Vec<Vec<Cell>>,
    /// Each row's sort keys, one per column; empty when it has none.
    keys: Vec<Vec<Key>>,
    /// The column sorted by and which way; `None` keeps the given order.
    sort: Option<(usize, ColumnSort)>,
    /// The rows in the order they are drawn: indices into `rows`.
    order: Vec<usize>,
    /// What to say when there are no rows.
    empty: SharedString,
    on_press: Option<OnPress>,
    /// Each row's market, where the list knows it: for a blotter to send
    /// and filter by.
    markets: Vec<Option<galata_desk_core::market::MarketId>>,
}

impl Grid {
    pub fn new(cols: Vec<Col>, empty: impl Into<SharedString>) -> Self {
        Self {
            cols,
            rows: Vec::new(),
            keys: Vec::new(),
            sort: None,
            order: Vec::new(),
            empty: empty.into(),
            on_press: None,
            markets: Vec::new(),
        }
    }

    /// Each row's market, in the order the rows were given.
    pub fn set_row_markets(&mut self, markets: Vec<Option<galata_desk_core::market::MarketId>>) {
        self.markets = markets;
    }

    /// The market of the row drawn at `row_ix`.
    pub fn market_at(&self, row_ix: usize) -> Option<&galata_desk_core::market::MarketId> {
        let ix = *self.order.get(row_ix)?;
        self.markets.get(ix)?.as_ref()
    }

    /// A copy with the same columns, rows and button handler, for drawing
    /// the same list in a second place. Its sort is its own.
    pub fn mirror(&self) -> Grid {
        let mut grid = Grid {
            cols: self.cols.clone(),
            rows: Vec::new(),
            keys: Vec::new(),
            sort: None,
            order: Vec::new(),
            empty: self.empty.clone(),
            on_press: self.on_press.clone(),
            markets: Vec::new(),
        };
        grid.copy_rows_from(self, None);
        grid
    }

    /// Take `other`'s rows and what it says when empty, keeping this grid's
    /// own sort. With `only`, just that market's rows.
    pub fn copy_rows_from(
        &mut self,
        other: &Grid,
        only: Option<&galata_desk_core::market::MarketId>,
    ) {
        self.empty = other.empty.clone();
        let keep = |ix: usize| match only {
            None => true,
            Some(market) => other.markets.get(ix).and_then(Option::as_ref) == Some(market),
        };
        let rows = (0..other.rows.len()).filter(|ix| keep(*ix));
        let mut cells = Vec::new();
        let mut keys = Vec::new();
        let mut markets = Vec::new();
        for ix in rows {
            cells.push(other.rows[ix].clone());
            if let Some(k) = other.keys.get(ix) {
                keys.push(k.clone());
            }
            markets.push(other.markets.get(ix).cloned().flatten());
        }
        self.set_keyed_rows(cells, keys);
        self.markets = markets;
    }

    /// Report presses of row buttons to `on_press`.
    pub fn on_press(mut self, on_press: OnPress) -> Self {
        self.on_press = Some(on_press);
        self
    }

    /// How many rows it holds.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn set_rows(&mut self, rows: Vec<Vec<Cell>>) {
        self.set_keyed_rows(rows, Vec::new());
    }

    /// Rows with their sort keys, in their default order. The current sort,
    /// if any, is applied to them.
    pub fn set_keyed_rows(&mut self, rows: Vec<Vec<Cell>>, keys: Vec<Vec<Key>>) {
        self.rows = rows;
        self.keys = keys;
        self.reorder();
    }

    fn reorder(&mut self) {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        if let Some((col, sort)) = self.sort.filter(|(_, s)| *s != ColumnSort::Default) {
            let key = |ix: usize| self.keys.get(ix).and_then(|k| k.get(col));
            // Stable: rows that tie keep their default order.
            order.sort_by(|&a, &b| compare(key(a), key(b), sort));
        }
        self.order = order;
    }

    fn row(&self, row_ix: usize) -> Option<&Vec<Cell>> {
        self.order.get(row_ix).and_then(|&ix| self.rows.get(ix))
    }

    /// Where the row's first cell runs on into the cell at `col_ix`: its
    /// words, and how far left of this cell they begin. The table clips each
    /// cell to its column, so each draws its own stretch of the words.
    fn run_on(&self, row_ix: usize, col_ix: usize) -> Option<(&Cell, f32)> {
        let row = self.row(row_ix)?;
        let first = row.first().filter(|c| c.spans && col_ix > 0)?;
        let free = (1..=col_ix).all(|ix| {
            row.get(ix).is_some_and(Cell::is_blank) && self.cols.get(ix).is_some_and(|c| !c.pinned)
        });
        free.then(|| (first, self.cols[..col_ix].iter().map(|c| c.width).sum()))
    }

    /// A column's cells as drawn, top to bottom, for tests.
    #[cfg(test)]
    pub fn column_texts(&self, col_ix: usize) -> Vec<String> {
        (0..self.order.len())
            .filter_map(|ix| self.row(ix).and_then(|r| r.get(col_ix)))
            .map(Cell::plain)
            .collect()
    }
}

/// Keep the grid's widths those its user dragged the columns to: a spanning
/// cell is drawn by them, and a refresh does not put the first widths back.
pub fn follow_widths(table: &Entity<TableState<Grid>>, cx: &mut App) {
    cx.subscribe(table, |table, event: &TableEvent, cx| {
        if let TableEvent::ColumnWidthsChanged(widths) = event {
            table.update(cx, |t, cx| {
                for (col, width) in t.delegate_mut().cols.iter_mut().zip(widths) {
                    col.width = f32::from(*width);
                }
                cx.notify();
            });
        }
    })
    .detach();
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.cols.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let col = &self.cols[col_ix];
        let mut column = Column::new(col.name, col.name)
            .width(px(col.width))
            .movable(false)
            .selectable(false);
        if col.pinned {
            column = column.fixed_right();
        }
        if col.sortable {
            // The header's control shows the sort the rows are in.
            column = column.sort(match self.sort {
                Some((ix, sort)) if ix == col_ix => sort,
                _ => ColumnSort::Default,
            });
        }
        if col.numeric {
            column.text_right()
        } else {
            column
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if let Some((first, before)) = self.run_on(row_ix, col_ix) {
            return div()
                .relative()
                .size_full()
                .child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .left(px(-before))
                        .gap_2()
                        .font_family(MONO)
                        .text_size(px(12.5))
                        .whitespace_nowrap()
                        .children(first.parts.iter().map(|(text, tone)| {
                            div()
                                .flex_shrink_0()
                                .text_color(tone.color())
                                .child(text.clone())
                        })),
                )
                .into_any_element();
        }
        let numeric = self.cols[col_ix].numeric;
        let Some(cell) = self.row(row_ix).and_then(|r| r.get(col_ix)) else {
            return div().into_any_element();
        };
        // A spinner turns; with reduced motion the glyph stays and the
        // button's name says what is happening.
        let still = cx.reduce_motion();
        let buttons = cell.buttons.iter().map(|b| {
            let on_press = self.on_press.clone();
            let (id, key) = (b.id, b.key);
            let button = Button::new(ElementId::NamedInteger(b.id.into(), b.key)).small();
            let button = match b.glyph {
                Glyph::Pencil => button.ghost().icon(crate::ui::pencil_icon()),
                Glyph::Cross => button.ghost().icon(Icon::new(IconName::Close)),
                // A word on its own reads as text: the outline says it can
                // be pressed.
                Glyph::Word(word) => button.outline().label(word),
            };
            button
                .tooltip(b.name.clone())
                .accessibility_label(b.name.clone())
                .disabled(b.disabled)
                .loading(b.busy && !still)
                .on_click(move |_, window, cx| {
                    if let Some(on_press) = &on_press {
                        on_press(id, key, window, cx);
                    }
                })
        });
        let buttons: Vec<_> = buttons.collect();
        if cell.parts.is_empty() {
            return h_flex()
                .w_full()
                .gap_1()
                .justify_end()
                .children(buttons)
                .into_any_element();
        }
        h_flex()
            .id(ElementId::NamedInteger(
                "cell".into(),
                (row_ix * 64 + col_ix) as u64,
            ))
            .w_full()
            .gap_2()
            .when(numeric, |d| d.justify_end())
            .font_family(MONO)
            .text_size(px(12.5))
            .whitespace_nowrap()
            .children(cell.parts.iter().map(|(text, tone)| {
                let piece = div().text_color(tone.color()).child(text.clone());
                if *tone == Tone::Tag {
                    piece
                        .px(px(5.))
                        .rounded(px(4.))
                        .bg(Palette::raise())
                        .text_size(px(11.))
                } else {
                    piece
                }
            }))
            .children(buttons)
            .into_any_element()
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        self.row(row_ix)
            .and_then(|r| r.get(col_ix))
            // A cell of buttons only has no words of its own: its buttons
            // are named.
            .filter(|c| !c.parts.is_empty())
            .map(|c| c.plain().into())
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.sort = Some((col_ix, sort));
        self.reorder();
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .justify_center()
            .text_color(Palette::faint())
            .child(self.empty.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spanning_cell_runs_on_over_blank_cells_only() {
        let mut grid = Grid::new(
            vec![
                Col::text("A", 100.),
                Col::text("B", 50.),
                Col::number("C", 40.),
                Col::number("D", 60.).pinned(),
            ],
            "none",
        );
        let blank = Cell::default;
        grid.set_rows(vec![
            vec![Cell::text("heading").spanning(), blank(), blank(), blank()],
            vec![
                Cell::text("heading").spanning(),
                blank(),
                Cell::text("1"),
                blank(),
            ],
            vec![Cell::muted("Net"), blank(), blank(), blank()],
        ]);
        let at = |row, col| grid.run_on(row, col).map(|(_, before)| before);
        assert_eq!(
            [at(0, 0), at(0, 1), at(0, 2)],
            [None, Some(100.), Some(150.)]
        );
        assert_eq!(at(0, 3), None, "a pinned column is not run over");
        assert_eq!([at(1, 1), at(1, 2)], [Some(100.), None]);
        assert_eq!(at(2, 1), None, "an ordinary row keeps to its cells");
    }
}
