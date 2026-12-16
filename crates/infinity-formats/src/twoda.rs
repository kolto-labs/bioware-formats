//! Infinity Engine text tables with a `2DA V1.0` signature.
//!
//! See the [IESDP wire description](https://gibberlings3.github.io/iesdp/file_formats/ie_formats/2da.htm).
//! Tokens retain their original byte encoding. Absent cells use the document's
//! default token. [`TwoDa`] writes canonical spacing. [`TwoDaDocument`] can
//! retain the original comments, spacing and line endings across cell edits.

use std::{borrow::Cow, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TwoDaError {
    InvalidSignature,
    InvalidDefault,
    MissingColumns,
    ExcessCells { line: usize },
    CellOutOfRange,
    InvalidToken,
}

impl fmt::Display for TwoDaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => f.write_str("expected Infinity Engine 2DA V1.0"),
            Self::InvalidDefault => f.write_str("expected one default token"),
            Self::MissingColumns => f.write_str("expected at least one column"),
            Self::ExcessCells { line } => write!(f, "line {line} has more cells than columns"),
            Self::CellOutOfRange => f.write_str("2DA cell is out of range"),
            Self::InvalidToken => {
                f.write_str("2DA tokens must be nonempty and contain no whitespace or NUL")
            }
        }
    }
}

impl std::error::Error for TwoDaError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row<'a> {
    label: &'a [u8],
    cells: Vec<Cow<'a, [u8]>>,
}

impl<'a> Row<'a> {
    pub fn label(&self) -> &'a [u8] {
        self.label
    }

    /// Stored cells, including any trailing cells without a declared column.
    pub fn cells(&self) -> &[Cow<'a, [u8]>] {
        &self.cells
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoDa<'a> {
    default: &'a [u8],
    columns: Vec<&'a [u8]>,
    rows: Vec<Row<'a>>,
}

impl<'a> TwoDa<'a> {
    /// Read a table and retain surplus cells found in some original game data.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, TwoDaError> {
        Self::parse_with_width_check(bytes, false)
    }

    /// Read a table and reject rows wider than the declared columns.
    pub fn parse_strict(bytes: &'a [u8]) -> Result<Self, TwoDaError> {
        Self::parse_with_width_check(bytes, true)
    }

    fn parse_with_width_check(bytes: &'a [u8], strict: bool) -> Result<Self, TwoDaError> {
        let mut lines = bytes.split(|&byte| byte == b'\n').enumerate();
        let (_, signature) = lines.next().ok_or(TwoDaError::InvalidSignature)?;
        if !words(signature).eq([&b"2DA"[..], &b"V1.0"[..]]) {
            return Err(TwoDaError::InvalidSignature);
        }

        let (_, default_line) = lines.next().ok_or(TwoDaError::InvalidDefault)?;
        let mut defaults = words(default_line);
        let default = defaults.next().ok_or(TwoDaError::InvalidDefault)?;
        if defaults.next().is_some() || !is_token(default) {
            return Err(TwoDaError::InvalidDefault);
        }

        let mut records = lines.filter(|(_, line)| {
            let first = words(line).next();
            first.is_some_and(|word| !word.starts_with(b"#") && !word.starts_with(b"//"))
        });

        let (_, column_line) = records.next().ok_or(TwoDaError::MissingColumns)?;
        let columns: Vec<_> = words(column_line).collect();
        if columns.iter().any(|column| !is_token(column)) {
            return Err(TwoDaError::InvalidToken);
        }

        let mut rows = Vec::new();
        for (number, record) in records {
            let mut tokens = words(record);
            let label = tokens.next().expect("nonempty record");
            let cells: Vec<_> = tokens.map(Cow::Borrowed).collect();
            if strict && cells.len() > columns.len() {
                return Err(TwoDaError::ExcessCells { line: number + 1 });
            }
            if !is_token(label) || cells.iter().any(|cell| !is_token(cell)) {
                return Err(TwoDaError::InvalidToken);
            }
            rows.push(Row { label, cells });
        }
        Ok(Self {
            default,
            columns,
            rows,
        })
    }

    pub fn default_value(&self) -> &'a [u8] {
        self.default
    }

    pub fn columns(&self) -> &[&'a [u8]] {
        &self.columns
    }

    pub fn rows(&self) -> &[Row<'a>] {
        &self.rows
    }

    /// Return the cell, using the default for cells beyond the last stored token.
    pub fn cell(&self, row: usize, column: usize) -> Option<&[u8]> {
        let row = self.rows.get(row)?;
        self.columns.get(column)?;
        Some(row.cells.get(column).map_or(self.default, Cow::as_ref))
    }

    /// Set a cell, filling any preceding unstored cells with the default token.
    pub fn set_cell(&mut self, row: usize, column: usize, value: &[u8]) -> Result<(), TwoDaError> {
        if !is_token(value) {
            return Err(TwoDaError::InvalidToken);
        }
        self.columns.get(column).ok_or(TwoDaError::CellOutOfRange)?;
        let cells = &mut self
            .rows
            .get_mut(row)
            .ok_or(TwoDaError::CellOutOfRange)?
            .cells;
        if cells.len() <= column {
            cells.resize(column + 1, Cow::Borrowed(self.default));
        }
        cells[column] = Cow::Owned(value.to_vec());
        Ok(())
    }

    /// Serialize a plaintext 2DA with normalized whitespace.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = b"2DA V1.0\n".to_vec();
        bytes.extend_from_slice(self.default);
        bytes.push(b'\n');
        for column in &self.columns {
            bytes.push(b' ');
            bytes.extend_from_slice(column);
        }
        bytes.push(b'\n');
        for row in &self.rows {
            bytes.extend_from_slice(row.label);
            for cell in &row.cells {
                bytes.push(b' ');
                bytes.extend_from_slice(cell);
            }
            bytes.push(b'\n');
        }
        bytes
    }
}

/// A source-backed Infinity 2DA editor.
///
/// Canonical output is the default. Use [`Self::to_bytes_preserving_layout`]
/// to retain source comments and formatting.
#[derive(Debug, Clone)]
pub struct TwoDaDocument<'a> {
    source: &'a [u8],
    table: TwoDa<'a>,
}

impl<'a> TwoDaDocument<'a> {
    /// Read a source document, retaining stock rows with surplus cells.
    pub fn parse(source: &'a [u8]) -> Result<Self, TwoDaError> {
        Ok(Self {
            source,
            table: TwoDa::parse(source)?,
        })
    }

    /// Read a source document with strict row-width validation.
    pub fn parse_strict(source: &'a [u8]) -> Result<Self, TwoDaError> {
        Ok(Self {
            source,
            table: TwoDa::parse_strict(source)?,
        })
    }

    /// Inspect the table and its stored cells.
    pub fn table(&self) -> &TwoDa<'a> {
        &self.table
    }

    /// Edit a declared cell, filling any preceding missing cells with the default.
    pub fn set_cell(&mut self, row: usize, column: usize, value: &[u8]) -> Result<(), TwoDaError> {
        self.table.set_cell(row, column, value)
    }

    /// Rebuild the table with normalized whitespace and line endings.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.table.to_bytes()
    }

    /// Keep source whitespace, comments, line endings and surplus cells.
    ///
    /// Replacements may have a different length. Newly stored cells are
    /// appended to their existing row with a single separating space.
    pub fn to_bytes_preserving_layout(&self) -> Vec<u8> {
        // The source was validated at construction, and cell edits only modify the
        // current table. Each original token borrows directly from `source`.
        let original = TwoDa::parse(self.source).expect("original source was validated");
        let position = |token: &[u8]| token.as_ptr() as usize - self.source.as_ptr() as usize;
        let mut output = Vec::with_capacity(self.source.len());
        let mut cursor = 0;
        for (before, after) in original.rows().iter().zip(self.table.rows()) {
            for (old, new) in before.cells().iter().zip(after.cells()) {
                if old != new {
                    let start = position(old);
                    output.extend_from_slice(&self.source[cursor..start]);
                    output.extend_from_slice(new);
                    cursor = start + old.len();
                }
            }
            let extra = &after.cells()[before.cells().len()..];
            if !extra.is_empty() {
                let last = before.cells().last().map_or(before.label(), Cow::as_ref);
                let end = position(last) + last.len();
                output.extend_from_slice(&self.source[cursor..end]);
                for token in extra {
                    output.push(b' ');
                    output.extend_from_slice(token);
                }
                cursor = end;
            }
        }
        output.extend_from_slice(&self.source[cursor..]);
        output
    }
}

fn words(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
}

fn is_token(token: &[u8]) -> bool {
    !token.is_empty()
        && !token
            .iter()
            .any(|byte| *byte == 0 || byte.is_ascii_whitespace())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_document_replaces_tokens_and_extends_short_rows() {
        let source =
            b"2DA V1.0\r\n0\r\n# comment\n   A\tB\r\nFIRST  x\t9   extra\r\n// comment\nLAST\t ";
        let mut document = TwoDaDocument::parse(source).unwrap();
        assert_eq!(document.to_bytes_preserving_layout(), source);
        assert!(TwoDaDocument::parse_strict(source).is_err());

        document.set_cell(0, 0, b"longer").unwrap();
        document.set_cell(1, 1, b"7").unwrap();
        assert_eq!(
            document.to_bytes_preserving_layout(),
            b"2DA V1.0\r\n0\r\n# comment\n   A\tB\r\nFIRST  longer\t9   extra\r\n// comment\nLAST 0 7\t "
        );
        let canonical = document.to_bytes();
        let table = TwoDa::parse(&canonical).unwrap();
        assert_eq!(table.cell(1, 0), Some(b"0".as_slice()));
        assert_eq!(table.cell(1, 1), Some(b"7".as_slice()));
        assert_eq!(table.rows()[0].cells()[2].as_ref(), b"extra");
    }

    #[test]
    fn preserves_stored_bytes_and_missing_cell_defaults() {
        let input = b" 2DA V1.0\r\n-1\r\n# fixture\r\n A B C\r\nSPARSE\r\nFULL caf\xe9 42 17\r\n";
        let mut table = TwoDa::parse(input).unwrap();
        assert!(table.rows()[0].cells().is_empty());
        assert_eq!(table.cell(0, 2), Some(b"-1".as_slice()));
        assert_eq!(table.cell(1, 0), Some(b"caf\xe9".as_slice()));
        table.set_cell(0, 1, b"23").unwrap();
        assert_eq!(table.cell(0, 1), Some(b"23".as_slice()));
        assert_eq!(table.cell(0, 2), Some(b"-1".as_slice()));
        assert_eq!(TwoDa::parse(&table.to_bytes()).unwrap(), table);
    }

    #[test]
    fn preserves_surplus_cells_when_editing_a_declared_column() {
        let input = b"2DA V1.0\n****\n A B\nROW first second extra1 extra2\n";
        let mut table = TwoDa::parse(input).unwrap();
        assert_eq!(table.columns().len(), 2);
        assert_eq!(table.rows()[0].cells().len(), 4);
        assert_eq!(table.cell(0, 2), None);
        assert_eq!(
            table.set_cell(0, 2, b"replacement"),
            Err(TwoDaError::CellOutOfRange)
        );
        table.set_cell(0, 1, b"changed").unwrap();
        let encoded = table.to_bytes();
        assert_eq!(
            encoded,
            b"2DA V1.0\n****\n A B\nROW first changed extra1 extra2\n"
        );
        assert_eq!(TwoDa::parse(&encoded).unwrap(), table);
    }

    #[test]
    fn rejects_other_signatures_and_malformed_cells() {
        assert_eq!(
            TwoDa::parse(b"2DA V2.0\n-1\n A\nROW 2\n"),
            Err(TwoDaError::InvalidSignature)
        );
        assert_eq!(
            TwoDa::parse(b"2DA V1.0\n\n A\nROW 2\n"),
            Err(TwoDaError::InvalidDefault)
        );
        assert_eq!(
            TwoDa::parse_strict(b"2DA V1.0\n-1\n A\nROW 2 3\n"),
            Err(TwoDaError::ExcessCells { line: 4 })
        );
        let mut table = TwoDa::parse(b"2DA V1.0\n-1\n A\nROW 2\n").unwrap();
        assert_eq!(
            table.set_cell(0, 0, b"two words"),
            Err(TwoDaError::InvalidToken)
        );
        assert_eq!(table.set_cell(0, 1, b"3"), Err(TwoDaError::CellOutOfRange));
    }
}
