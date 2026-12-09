use super::{Camera, ViewportPanel};
use crate::workspace::{validate_construction_plane, CameraMetadataV1};
use mantis_kernel::Plane;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_NAMED_VIEWS: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct NamedViewport {
    name: String,
    camera: CameraMetadataV1,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    construction_plane: Option<Plane>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NamedViewportViews(BTreeMap<String, NamedViewport>);

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Use a view name with 1 to 64 characters.".into());
    }
    Ok(())
}

impl NamedViewportViews {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.0.len() > MAX_NAMED_VIEWS {
            return Err(format!(
                "A workspace can save up to {MAX_NAMED_VIEWS} named views."
            ));
        }
        for (key, view) in &self.0 {
            check_name(&view.name)?;
            if *key != view.name.to_lowercase()
                || view.name.split_whitespace().collect::<Vec<_>>().join(" ") != view.name
            {
                return Err("Workspace contains an invalid named view key.".into());
            }
            view.camera.validate()?;
            if let Some(plane) = &view.construction_plane {
                validate_construction_plane(plane)?;
            }
        }
        Ok(())
    }

    pub(super) fn menu_entries(
        &self,
        camera: Camera,
        plane: Option<Plane>,
    ) -> impl Iterator<Item = (&str, bool)> {
        let current = CameraMetadataV1::from(camera);
        self.0.values().map(move |view| {
            (
                view.name.as_str(),
                view.camera == current && view.construction_plane == plane,
            )
        })
    }
}

impl ViewportPanel {
    pub fn named_view_command(&mut self, args: &[&str]) -> Result<String, String> {
        let Some((action, name)) = args.split_first() else {
            return Err(
                "Use NamedView save, update, restore, or delete followed by a name.".into(),
            );
        };
        let name = name.join(" ");
        check_name(&name)?;
        let key = name.to_lowercase();
        match action.to_ascii_lowercase().as_str() {
            "save" | "update" => {
                let update = action.eq_ignore_ascii_case("update");
                let construction_plane = self.explicit_construction_plane();
                let views = &mut self.named_views.0;
                let display = if let Some(view) = views.get(&key) {
                    if !update {
                        return Err(format!(
                            "Named view ‘{}’ exists. Use NamedView update to replace it.",
                            view.name
                        ));
                    }
                    view.name.clone()
                } else {
                    if update {
                        return Err(format!("Named view ‘{name}’ was not found."));
                    }
                    if views.len() >= MAX_NAMED_VIEWS {
                        return Err(format!(
                            "A workspace can save up to {MAX_NAMED_VIEWS} named views."
                        ));
                    }
                    name
                };
                views.insert(
                    key,
                    NamedViewport {
                        name: display.clone(),
                        camera: self.camera.into(),
                        construction_plane,
                    },
                );
                Ok(if update {
                    format!("Updated view ‘{display}’.")
                } else {
                    format!("Saved view ‘{display}’.")
                })
            }
            "restore" => {
                let view = self
                    .named_views
                    .0
                    .get(&key)
                    .ok_or_else(|| format!("Named view ‘{name}’ was not found."))?;
                let camera = Camera::from(&view.camera);
                if let Some(plan) = camera.plan {
                    if self
                        .camera
                        .plan
                        .is_none_or(|previous| previous.projection_plane != plan.projection_plane)
                    {
                        self.construction_plane_history.remove(&None);
                    }
                }
                self.camera = camera;
                let plane = view.construction_plane;
                let display = view.name.clone();
                self.apply_construction_plane(plane);
                Ok(format!("Restored view ‘{display}’."))
            }
            "delete" => {
                let view = self
                    .named_views
                    .0
                    .remove(&key)
                    .ok_or_else(|| format!("Named view ‘{name}’ was not found."))?;
                Ok(format!("Deleted view ‘{}’.", view.name))
            }
            _ => Err("Use NamedView save, update, restore, or delete followed by a name.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::CameraView;
    use mantis_kernel::Vec3;

    #[test]
    fn named_view_round_trip_restores_camera_and_construction_plane() {
        let mut viewport = ViewportPanel::new();
        viewport.camera.view = CameraView::Top;
        viewport.camera.target = Vec3::new(4.0, 1.0, 2.0);
        viewport.camera.distance = 7.5;
        viewport
            .set_construction_plane(&["Origin", "2", "3", "4"])
            .unwrap();
        let initial_camera = CameraMetadataV1::from(viewport.camera);
        let initial_plane = viewport.construction_plane();
        viewport
            .named_view_command(&["save", "Fixture", "Top"])
            .unwrap();
        assert!(viewport
            .named_view_command(&["save", "fixture", "top"])
            .is_err());
        let serialized = serde_json::to_string(&viewport.named_views).unwrap();
        viewport.named_views = serde_json::from_str(&serialized).unwrap();
        viewport.named_views.validate().unwrap();
        viewport.camera.view = CameraView::Right;
        viewport.camera.target = Vec3::ZERO;
        viewport.camera.distance = 15.0;
        viewport
            .named_view_command(&["restore", "fixture", "top"])
            .unwrap();
        assert_eq!(CameraMetadataV1::from(viewport.camera), initial_camera);
        assert_eq!(viewport.construction_plane(), initial_plane);
        assert_eq!(
            viewport
                .named_views
                .menu_entries(viewport.camera, viewport.explicit_construction_plane())
                .next(),
            Some(("Fixture Top", true))
        );
    }

    #[test]
    fn explicit_update_and_delete_preserve_default_plane_behavior() {
        let mut viewport = ViewportPanel::new();
        viewport.named_view_command(&["save", "Detail"]).unwrap();
        viewport.camera.distance = 4.0;
        viewport.named_view_command(&["update", "detail"]).unwrap();
        viewport
            .set_construction_plane(&["Origin", "1", "2", "3"])
            .unwrap();
        viewport.camera.distance = 20.0;
        viewport.named_view_command(&["restore", "Detail"]).unwrap();
        assert_eq!(viewport.camera.distance, 4.0);
        assert!(viewport.construction_planes.is_empty());
        viewport.named_view_command(&["delete", "DETAIL"]).unwrap();
        assert!(viewport.named_views.is_empty());
        assert!(viewport.named_view_command(&["restore", "detail"]).is_err());
    }
}
