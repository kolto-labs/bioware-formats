//! Texture metadata used by Aurora and Odyssey.
//!
//! The editor preserves unknown directives, duplicates, and original line endings.

use std::fmt;
use std::ops::Range;

use crate::latin1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxiError {
    /// One-based source line, when validating an existing document.
    pub line: Option<usize>,
    pub message: &'static str,
}

impl fmt::Display for TxiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "TXI line {line}: ")?;
        }
        f.write_str(self.message)
    }
}

impl std::error::Error for TxiError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corners {
    UpperLeft,
    LowerRight,
}

impl Corners {
    fn name(self) -> &'static str {
        match self {
            Self::UpperLeft => "upperleftcoords",
            Self::LowerRight => "lowerrightcoords",
        }
    }

    fn is_block(name: &str) -> bool {
        [Self::UpperLeft, Self::LowerRight]
            .iter()
            .any(|corner| name.eq_ignore_ascii_case(corner.name()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coordinate {
    pub u: f32,
    pub v: f32,
    pub z: f32,
}

impl Coordinate {
    fn finite(self) -> bool {
        [self.u, self.v, self.z].into_iter().all(f32::is_finite)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TxiFile {
    lines: Vec<String>,
}

impl TxiFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, TxiError> {
        let text = latin1::decode(bytes);
        let file = Self {
            lines: text.split_inclusive('\n').map(str::to_owned).collect(),
        };
        file.directives()?;
        Ok(file)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        latin1::encode(&self.lines.concat())
    }

    /// Return the last version of a scalar setting, like an engine parser.
    pub fn scalar(&self, name: &str) -> Option<&str> {
        if Corners::is_block(name) {
            return None;
        }
        self.directives().ok()?.into_iter().rev().find_map(|item| {
            if name.eq_ignore_ascii_case("decal") && item.name.eq_ignore_ascii_case("decal1") {
                Some("1")
            } else {
                item.name.eq_ignore_ascii_case(name).then_some(item.args)
            }
        })
    }

    /// Replace a scalar setting or append it to the document.
    pub fn set_scalar(&mut self, name: &str, value: &str) -> Result<(), TxiError> {
        if name.is_empty()
            || !name.as_bytes()[0].is_ascii_alphabetic()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || Corners::is_block(name)
            || name.eq_ignore_ascii_case("decal1")
        {
            return Err(new_error("expected a scalar TXI directive name"));
        }
        if !value
            .bytes()
            .all(|byte| matches!(byte, b'\t' | b' '..=b'~'))
        {
            return Err(new_error("a scalar value must be one ASCII line"));
        }
        validate_scalar(name, value.trim()).map_err(new_error)?;
        let item = self.directives()?.into_iter().rev().find(|item| {
            item.name.eq_ignore_ascii_case(name)
                || (name.eq_ignore_ascii_case("decal") && item.name.eq_ignore_ascii_case("decal1"))
        });
        if let Some(item) = item {
            let index = item.lines.start;
            let original = &self.lines[index];
            let body = original.trim_end_matches(['\r', '\n']);
            let ending = &original[body.len()..];
            let trimmed = body.trim_start();
            let spelling = if item.name.eq_ignore_ascii_case("decal1") {
                name
            } else {
                item.name
            };
            let after_name = &trimmed[item.name.len()..];
            let spacing = if item.args.is_empty() {
                " "
            } else {
                &after_name[..after_name.len() - after_name.trim_start().len()]
            };
            let indent = &body[..body.len() - trimmed.len()];
            let trailing = &body[body.trim_end().len()..];
            self.lines[index] = format!(
                "{indent}{spelling}{spacing}{}{trailing}{ending}",
                value.trim()
            );
        } else {
            let ending = self.append_ending();
            self.lines.push(format!("{name} {}{ending}", value.trim()));
        }
        Ok(())
    }

    pub fn coordinates(&self, corners: Corners) -> Result<Option<Vec<Coordinate>>, TxiError> {
        let item = self
            .directives()?
            .into_iter()
            .rev()
            .find(|item| item.name.eq_ignore_ascii_case(corners.name()));
        item.map(|item| {
            (item.lines.start + 1..item.lines.end)
                .filter(|&line| !self.lines[line].trim().is_empty())
                .map(|line| coordinate(&self.lines[line], line))
                .collect()
        })
        .transpose()
    }

    /// Replace the last coordinate block of this kind.
    pub fn set_coordinates(
        &mut self,
        corners: Corners,
        points: &[Coordinate],
    ) -> Result<(), TxiError> {
        if points.iter().any(|point| !point.finite()) {
            return Err(new_error("coordinates must be finite"));
        }
        let range = self.directives()?.into_iter().rev().find_map(|item| {
            item.name
                .eq_ignore_ascii_case(corners.name())
                .then_some(item.lines)
        });
        let ending = match &range {
            Some(lines) if self.lines[lines.start].ends_with("\r\n") => "\r\n",
            Some(_) => "\n",
            None => self.append_ending(),
        };
        let block = std::iter::once(format!("{} {}{ending}", corners.name(), points.len())).chain(
            points
                .iter()
                .map(|p| format!("{} {} {}{ending}", p.u, p.v, p.z)),
        );
        let range = range.unwrap_or(self.lines.len()..self.lines.len());
        self.lines.splice(range, block);
        Ok(())
    }

    /// Check the shape of known coordinate blocks and commonly used settings.
    pub fn validate(&self) -> Result<(), TxiError> {
        for item in self.directives()? {
            validate_scalar(item.name, item.args)
                .map_err(|message| at_line(item.lines.start, message))?;
        }
        Ok(())
    }

    fn append_ending(&mut self) -> &'static str {
        let ending = self
            .lines
            .iter()
            .find_map(|line| {
                line.ends_with('\n')
                    .then_some(if line.ends_with("\r\n") { "\r\n" } else { "\n" })
            })
            .unwrap_or("\n");
        if let Some(last) = self.lines.last_mut() {
            if !last.ends_with('\n') {
                last.push_str(ending);
            }
        }
        ending
    }

    fn directives(&self) -> Result<Vec<Directive<'_>>, TxiError> {
        let mut directives = Vec::new();
        let mut line = 0;
        while let Some(raw) = self.lines.get(line) {
            let start = line;
            line += 1;
            let trimmed = raw.trim();
            let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
            let (name, args) = trimmed.split_at(end);
            if name.is_empty() {
                continue;
            }
            let args = args.trim();
            if Corners::is_block(name) {
                let mut left = args
                    .parse::<usize>()
                    .map_err(|_| at_line(start, "invalid coordinate count"))?;
                while left > 0 {
                    let row = self
                        .lines
                        .get(line)
                        .ok_or_else(|| at_line(start, "coordinate block is truncated"))?;
                    if !row.trim().is_empty() {
                        coordinate(row, line)?;
                        left -= 1;
                    }
                    line += 1;
                }
            }
            directives.push(Directive {
                name,
                args,
                lines: start..line,
            });
        }
        Ok(directives)
    }
}

struct Directive<'a> {
    name: &'a str,
    args: &'a str,
    lines: Range<usize>,
}

fn coordinate(text: &str, index: usize) -> Result<Coordinate, TxiError> {
    let mut parts = text.split_ascii_whitespace();
    let mut next = || parts.next().and_then(|p| p.parse::<f32>().ok());
    match (next(), next(), next(), parts.next()) {
        (Some(u), Some(v), Some(z), None) if [u, v, z].into_iter().all(f32::is_finite) => {
            Ok(Coordinate { u, v, z })
        }
        _ => Err(at_line(index, "expected three finite coordinate values")),
    }
}

fn validate_scalar(name: &str, value: &str) -> Result<(), &'static str> {
    let key = name.to_ascii_lowercase();
    match key.as_str() {
        "mipmap" | "decal" | "clamp" | "candownsample" | "compresstexture"
            if !matches!(value, "0" | "1") =>
        {
            Err("expected 0 or 1")
        }
        "blending"
            if !["default", "additive", "punchthrough"]
                .iter()
                .any(|v| value.eq_ignore_ascii_case(v)) =>
        {
            Err("expected default, additive, or punchthrough blending")
        }
        "numx" | "numy" | "rows" | "cols"
            if value.parse::<u32>().map_or(true, |number| number == 0) =>
        {
            Err("expected a positive integer")
        }
        "fps"
            if value
                .parse::<f32>()
                .map_or(true, |number| !number.is_finite() || number < 0.0) =>
        {
            Err("expected a nonnegative frame rate")
        }
        _ => Ok(()),
    }
}

fn at_line(index: usize, message: &'static str) -> TxiError {
    TxiError {
        line: Some(index + 1),
        message,
    }
}

fn new_error(message: &'static str) -> TxiError {
    TxiError {
        line: None,
        message,
    }
}
