//! From a postal code to a place, roughly.

use std::fmt;

/// See `crates/server/data/SOURCES.md` for where it comes from, and `tools/postal_codes.py` for its format.
const TABLE: &[u8] = include_bytes!("../../data/postal_codes.bin");

/// Cells in a degree.
#[allow(dead_code)]
const CELLS: f64 = 20.0;

/// A Japanese postal code of 7 digits, whether there is one or not.
///
/// Tells where somebody lives, so only the owner of the home may get it, and `Debug` shows nothing of it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct PostalCode(u32);

impl PostalCode {
    /// Accepts nothing but the digits.
    pub fn parse(text: &str) -> Option<Self> {
        let is_code = text.len() == 7 && text.bytes().all(|b| b.is_ascii_digit());
        is_code.then(|| text.parse().ok().map(Self))?
    }

    /// The digits.
    pub fn expose(self) -> String {
        format!("{:07}", self.0)
    }

    /// The cell that it is in. `None` if it is not in the table.
    pub fn cell(self) -> Option<Cell> {
        runs(TABLE).find_map(|run| (run.first..=run.last).contains(&self.0).then_some(run.cell))
    }
}

impl fmt::Debug for PostalCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PostalCode(hidden)")
    }
}

/// A part of the map of 0.05° in both directions, which is about 5 km. Nothing more exact than its middle
/// leaves the server.
///
/// Also not for the log, since it tells roughly where a home is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Cell {
    row: i32,
    column: i32,
}

#[allow(dead_code)]
impl Cell {
    /// Latitude and longitude of its middle.
    pub fn middle(self) -> (f64, f64) {
        let middle = |number: i32| (f64::from(number) + 0.5) / CELLS;
        (middle(self.row), middle(self.column))
    }

    /// The same in whole degrees, which is about 100 km.
    pub fn whole_degrees(self) -> (i32, i32) {
        let (latitude, longitude) = self.middle();
        (latitude.round() as i32, longitude.round() as i32)
    }
}

impl fmt::Debug for Cell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cell(hidden)")
    }
}

/// Codes that follow each other and are in the same cell.
struct Run {
    first: u32,
    last: u32,
    cell: Cell,
}

/// Reads the table from its start. That takes a fraction of a millisecond, so nothing is kept of it.
fn runs(mut table: &[u8]) -> impl Iterator<Item = Run> {
    let mut next = 0;
    let mut cell = Cell { row: 0, column: 0 };
    std::iter::from_fn(move || {
        let first = next + number(&mut table)?;
        let last = first + number(&mut table)?;
        cell.row += signed(number(&mut table)?);
        cell.column += signed(number(&mut table)?);
        next = last + 1;
        Some(Run { first, last, cell })
    })
}

/// Takes a number in LEB128 from the start. `None` at the end.
fn number(table: &mut &[u8]) -> Option<u32> {
    let mut number = 0;
    for shift in (0..32).step_by(7) {
        let byte;
        (byte, *table) = table.split_first()?;
        number |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(number);
        }
    }
    None
}

/// Undoes zigzag, which counts 0, -1, 1, -2, 2 and so on.
fn signed(number: u32) -> i32 {
    (number >> 1).cast_signed() ^ -(number & 1).cast_signed()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn only_seven_digits_are_a_postal_code() {
        for text in ["1000001", "0000000", "9999999"] {
            assert_eq!(PostalCode::parse(text).unwrap().expose(), text);
        }
        for text in [
            "",
            "100000",
            "10000001",
            "100-0001",
            "+100001",
            " 100001",
            "1000001\n",
            "100000a",
            "１００００",
            "１０００００１",
        ] {
            assert_eq!(PostalCode::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn known_places_are_where_they_should_be() {
        for (code, latitude, longitude) in [
            ("1000001", 35.675, 139.775), // Tokyo, the palace
            ("0600001", 43.025, 141.325), // Sapporo
            ("5300001", 34.675, 135.475), // Osaka, Umeda
            ("4600001", 35.175, 136.875), // Nagoya, the castle
            ("9000001", 26.225, 127.675), // Naha
            ("1002101", 27.075, 142.225), // Chichijima
            ("9070001", 24.325, 124.125), // Ishigaki
        ] {
            let (north, east) = PostalCode::parse(code).unwrap().cell().unwrap().middle();
            assert!((north - latitude).abs() < 1e-9, "{code}: {north}");
            assert!((east - longitude).abs() < 1e-9, "{code}: {east}");
        }
        let palace = PostalCode::parse("1000001").unwrap().cell().unwrap();
        assert_eq!(palace.whole_degrees(), (36, 140));
    }

    #[test]
    fn a_code_that_does_not_exist_has_no_place() {
        // The second one is between others.
        for code in ["0000000", "1000099", "9999999"] {
            assert_eq!(PostalCode::parse(code).unwrap().cell(), None, "{code}");
        }
    }

    #[test]
    fn the_table_is_complete_and_within_japan() {
        let (mut codes, mut cells, mut before) = (0, HashSet::new(), None);
        for run in runs(TABLE) {
            assert!(before < Some(run.first) && run.first <= run.last);
            before = Some(run.last);
            codes += run.last - run.first + 1;
            cells.insert(run.cell);
            let (latitude, longitude) = run.cell.middle();
            assert!((20.0..46.0).contains(&latitude));
            assert!((122.0..154.0).contains(&longitude));
        }
        assert_eq!((codes, cells.len()), (142_577, 7951));
        assert!(before <= Some(9_999_999));
    }

    /// Whoever prints one of them by accident tells nobody where a home is.
    #[test]
    fn neither_is_shown_when_it_is_printed() {
        let code = PostalCode::parse("1000001").unwrap();
        let text = format!("{code:?} {:?}", code.cell());
        assert_eq!(text, "PostalCode(hidden) Some(Cell(hidden))");
    }
}
