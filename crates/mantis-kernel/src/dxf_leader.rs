//! Resolve straight DXF LEADER entities and their separately stored MTEXT labels.

use super::{plain_mtext, take_entity, DxfLeader, Fields, Group, MAX_ENTITIES};
use crate::Vec3;
use std::collections::{BTreeMap, BTreeSet};

const MAX_EDITABLE_LEADER_POINTS: usize = 32;

#[derive(Default)]
pub(super) struct LeaderReferences {
    pub(super) leaders: BTreeMap<usize, DxfLeader>,
    pub(super) claimed_text: BTreeSet<usize>,
}

impl LeaderReferences {
    pub(super) fn collect<'a>(mut groups: &'a [Group<'a>], scale: f64) -> Result<Self, String> {
        let mut result = Self::default();
        if !groups.iter().any(|group| group.is(0, "LEADER")) {
            return Ok(result);
        }
        let total_groups = groups.len();
        let mut annotations = BTreeMap::new();
        let mut references = Vec::new();
        while let Some(record) = take_entity(groups)? {
            let offset = total_groups - groups.len();
            groups = record.rest;
            if record.entity.is(0, "LEADER") {
                if let Some(handle) = annotation_handle(record.fields)
                    .map_err(|error| format!("DXF LEADER: {error}"))?
                {
                    references.push((offset, handle, record.fields));
                }
            } else if record.entity.is(0, "MTEXT") && record.fields.flags(67)? == 0 {
                if let Some(handle) = handle(record.fields, 5) {
                    let label = plain_mtext(record.fields)
                        .filter(|text| !text.contains('\n'))
                        .map(|text| (offset, text));
                    annotations
                        .entry(handle)
                        .and_modify(|existing| *existing = None)
                        .or_insert(label);
                }
            }
            if annotations.len() + references.len() > MAX_ENTITIES {
                return Err("DXF exceeds 10,000 drawing entities.".into());
            }
        }
        for (offset, handle, fields) in references {
            let Some(Some((annotation_offset, text))) = annotations.get(&handle) else {
                continue;
            };
            let Some(points) =
                leader_points(fields, scale).map_err(|error| format!("DXF LEADER: {error}"))?
            else {
                continue;
            };
            let leader = DxfLeader {
                points,
                text: text.clone(),
            };
            if leader.valid_annotation() {
                result.leaders.insert(offset, leader);
                result.claimed_text.insert(*annotation_offset);
            }
        }
        Ok(result)
    }
}

fn handle(fields: Fields<'_>, code: i16) -> Option<u64> {
    let value = u64::from_str_radix(fields.get(code)?, 16).ok()?;
    (value != 0).then_some(value)
}

fn annotation_handle(fields: Fields<'_>) -> Result<Option<u64>, String> {
    if fields.flags(67)? != 0 || fields.flags(72)? != 0 || fields.flags(73)? != 0 {
        return Ok(None);
    }
    Ok(handle(fields, 340))
}

fn leader_points(fields: Fields<'_>, scale: f64) -> Result<Option<Vec<Vec3>>, String> {
    let mut remaining = fields.0;
    let mut points = Vec::new();
    while let Some(first) = remaining.iter().position(|group| group.code == 10) {
        if points.len() == MAX_EDITABLE_LEADER_POINTS {
            return Ok(None);
        }
        remaining = &remaining[first..];
        let end = remaining[1..]
            .iter()
            .position(|group| group.code == 10)
            .map_or(remaining.len(), |index| index + 1);
        points.push(Fields(&remaining[..end]).point(10, scale)?);
        remaining = &remaining[end..];
    }
    Ok(Some(points))
}
