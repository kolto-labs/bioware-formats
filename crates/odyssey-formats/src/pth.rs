//! Typed Odyssey path graphs stored as `PTH V3.2` GFF resources.

use crate::error::{PatchError, Result};
use crate::gff::{FieldValue, GffField, GffFile, GffStruct};

const POINTS: &str = "Path_Points";
// The Odyssey field names spell "connection" with one n.
const CONNECTIONS: &str = "Path_Conections";
const COUNT: &str = "Conections";
const FIRST: &str = "First_Conection";
const DESTINATION: &str = "Destination";

/// A two-dimensional area point and its ordered, zero-based outgoing destinations.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub position: [f32; 2],
    pub destinations: Vec<u32>,
}

/// Ordered navigation points shared by KotOR I and II.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PathGraph {
    pub points: Vec<Point>,
}

impl PathGraph {
    /// Read the navigation graph. Missing typed fields use Odyssey's zero defaults.
    ///
    /// Unknown GFF fields and struct IDs are outside this graph representation.
    /// Use the GFF codec for an exact representation of an existing file.
    pub fn parse(bytes: &[u8], path: &str) -> Result<Self> {
        if !bytes.starts_with(b"PTH V3.2") {
            return Err(invalid("expected PTH V3.2"));
        }
        let file = GffFile::parse(bytes, path)?;
        let points = list(&file.root, POINTS)?;
        let edges = list(&file.root, CONNECTIONS)?;
        let mut claimed = vec![false; edges.len()];
        let mut graph = Self {
            points: Vec::with_capacity(points.len()),
        };
        for (index, source) in points.iter().enumerate() {
            let position = [coordinate(source, "X")?, coordinate(source, "Y")?];
            let count = dword(source, COUNT)? as usize;
            let mut destinations = Vec::new();
            if count != 0 {
                let first = dword(source, FIRST)? as usize;
                let end = first
                    .checked_add(count)
                    .filter(|&end| end <= edges.len())
                    .ok_or_else(|| {
                        invalid(format!("point {index} has an invalid connection range"))
                    })?;
                if claimed[first..end].iter().any(|&used| used) {
                    return Err(invalid(format!(
                        "point {index} reuses another point's connection records"
                    )));
                }
                claimed[first..end].fill(true);
                destinations.reserve(count);
                for edge in &edges[first..end] {
                    let destination = dword(edge, DESTINATION)?;
                    check_destination(index, destination, points.len())?;
                    destinations.push(destination);
                }
            }
            graph.points.push(Point {
                position,
                destinations,
            });
        }
        Ok(graph)
    }

    /// Write a canonical PTH with contiguous connection ranges in point order.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut points = Vec::with_capacity(self.points.len());
        let mut edges = Vec::new();
        for (index, point) in self.points.iter().enumerate() {
            let [x, y] = point.position;
            if !x.is_finite() || !y.is_finite() {
                return Err(invalid(format!(
                    "point {index} has a non-finite coordinate"
                )));
            }
            let first = u32::try_from(edges.len()).map_err(|_| invalid("too many connections"))?;
            let count = u32::try_from(point.destinations.len())
                .map_err(|_| invalid("too many connections"))?;
            first
                .checked_add(count)
                .ok_or_else(|| invalid("too many connections"))?;

            let mut point_record = GffStruct::new();
            point_record.type_id = 2;
            point_record.add_field(GffField::new(COUNT, FieldValue::Dword(count)));
            point_record.add_field(GffField::new(FIRST, FieldValue::Dword(first)));
            point_record.add_field(GffField::new("X", FieldValue::Float(x)));
            point_record.add_field(GffField::new("Y", FieldValue::Float(y)));
            points.push(point_record);

            for &destination in &point.destinations {
                check_destination(index, destination, self.points.len())?;
                let mut edge = GffStruct::new();
                edge.type_id = 3;
                edge.add_field(GffField::new(DESTINATION, FieldValue::Dword(destination)));
                edges.push(edge);
            }
        }
        let mut file = GffFile::new_file("PTH ", "path.pth");
        file.root
            .add_field(GffField::new(CONNECTIONS, FieldValue::List(edges)));
        file.root
            .add_field(GffField::new(POINTS, FieldValue::List(points)));
        file.to_bytes()
    }
}

fn list<'a>(node: &'a GffStruct, label: &str) -> Result<&'a [GffStruct]> {
    match node.field(label).map(|field| &field.value) {
        None => Ok(&[]),
        Some(FieldValue::List(items)) => Ok(items),
        Some(_) => Err(invalid(format!("{label} must be a list"))),
    }
}

fn dword(node: &GffStruct, label: &str) -> Result<u32> {
    match node.field(label).map(|field| &field.value) {
        None => Ok(0),
        Some(FieldValue::Dword(value)) => Ok(*value),
        Some(_) => Err(invalid(format!("{label} must be a DWORD"))),
    }
}

fn coordinate(node: &GffStruct, label: &str) -> Result<f32> {
    match node.field(label).map(|field| &field.value) {
        None => Ok(0.0),
        Some(FieldValue::Float(value)) if value.is_finite() => Ok(*value),
        Some(_) => Err(invalid(format!("{label} must be a finite float"))),
    }
}

fn check_destination(source: usize, destination: u32, count: usize) -> Result<()> {
    if destination as usize >= count {
        return Err(invalid(format!(
            "point {source} links to missing point {destination}"
        )));
    }
    Ok(())
}

fn invalid(message: impl std::fmt::Display) -> PatchError {
    PatchError::general(1, format!("PTH: {message}"))
}
