use crate::check_text;
use mantis_graph::{
    geometry::{GeometryData, GeometryRecord},
    NodeId,
};
use mantis_kernel::{Curve, Mesh, Vec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Rhino,
    Grasshopper,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub source: Source,
    #[serde(default)]
    pub variables: BTreeMap<String, f64>,
    pub objects: Vec<Object>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Point,
    Polyline,
    Mesh,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    pub id: String,
    pub kind: Kind,
    pub points: Vec<[f64; 3]>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub triangles: Vec<[u32; 3]>,
}

impl Object {
    pub(crate) fn node_id(&self) -> NodeId {
        let digest = Sha256::digest(format!("mantiscad.review.object.v1\0{}", self.id));
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        NodeId(u128::from_be_bytes(id))
    }

    fn check(&self) -> Result<(), String> {
        check_text(&self.id, 120)?;
        let valid = match self.kind {
            Kind::Point => self.points.len() == 1 && self.triangles.is_empty() && !self.closed,
            Kind::Polyline => {
                self.triangles.is_empty() && self.points.len() >= if self.closed { 3 } else { 2 }
            }
            Kind::Mesh => !self.closed && self.points.len() >= 3 && !self.triangles.is_empty(),
        };
        valid
            .then_some(())
            .ok_or_else(|| "Invalid point, curve or mesh.".into())
    }

    pub(crate) fn encode(self) -> Result<String, String> {
        self.check()?;
        let points: Vec<_> = self
            .points
            .into_iter()
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .collect();
        let geometry = match self.kind {
            Kind::Point => GeometryData::Point { point: points[0] },
            Kind::Polyline => GeometryData::Curve {
                curve: Curve::Polyline {
                    points,
                    closed: self.closed,
                },
            },
            Kind::Mesh => GeometryData::Mesh {
                mesh: Mesh {
                    positions: points,
                    indices: self.triangles,
                    normals: Vec::new(),
                },
            },
        };
        GeometryRecord {
            name: self.id,
            layer: String::new(),
            source: None,
            geometry,
        }
        .to_json()
    }

    pub(crate) fn decode(id: NodeId, text: &str) -> Result<Self, String> {
        let record = GeometryRecord::from_json(text)?;
        if record.source.is_some() || !record.layer.is_empty() {
            return Err("Source archives are not permitted in reviews.".into());
        }
        let (kind, points, closed, triangles) = match record.geometry {
            GeometryData::Point { point } => (Kind::Point, vec![point], false, vec![]),
            GeometryData::Curve {
                curve: Curve::Polyline { points, closed },
            } => (Kind::Polyline, points, closed, vec![]),
            GeometryData::Mesh { mesh } if mesh.normals.is_empty() => {
                (Kind::Mesh, mesh.positions, false, mesh.indices)
            }
            _ => return Err("Unsupported review geometry.".into()),
        };
        let object = Self {
            id: record.name,
            kind,
            points: points.into_iter().map(|p| [p.x, p.y, p.z]).collect(),
            closed,
            triangles,
        };
        object.check()?;
        if object.node_id() != id {
            return Err("Mismatched review object ID.".into());
        }
        Ok(object)
    }
}
