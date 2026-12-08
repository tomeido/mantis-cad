use crate::math::EPS;
use crate::{Mat4, Vec3};

pub(crate) struct Frame {
    pub tangent: Vec3,
    pub normal: Vec3,
    pub binormal: Vec3,
}

impl Frame {
    pub fn new(tangent: Vec3, normal: Vec3) -> Self {
        let binormal = tangent.cross(normal).normalized();
        let normal = binormal.cross(tangent).normalized();
        Self {
            tangent,
            normal,
            binormal,
        }
    }

    pub fn local(&self, v: Vec3) -> Vec3 {
        Vec3::new(
            v.dot(self.normal),
            v.dot(self.binormal),
            v.dot(self.tangent),
        )
    }

    pub fn world(&self, v: Vec3) -> Vec3 {
        self.normal * v.x + self.binormal * v.y + self.tangent * v.z
    }

    pub fn transported_to(&self, tangent: Vec3) -> Option<Self> {
        let axis = self.tangent.cross(tangent);
        let sine = axis.length();
        let cosine = self.tangent.dot(tangent);
        if sine <= EPS && cosine < 0.0 {
            return None;
        }
        let normal = if sine > EPS {
            Mat4::rotation_axis(Vec3::ZERO, axis, sine.atan2(cosine)).transform_vector(self.normal)
        } else {
            self.normal
        };
        Some(Self::new(tangent, normal))
    }
}
