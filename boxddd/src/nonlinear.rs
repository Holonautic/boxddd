#![cfg_attr(all(target_arch = "wasm32", boxddd_wasm_provider), allow(dead_code))]

//! Bilateral screw-motion conservative advancement and EPA-free contact queries.

use crate::Foundation;
use crate::collision::ShapeProxy;
use crate::core::{callback_state, validation};
use crate::error::Result;
use crate::shapes::{Capsule, Hull, Sphere};
use crate::types::{Transform, Vec3};
use crate::voxel::VoxelData;
use boxddd_sys::ffi;
use std::ptr;

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Constant linear and angular rigid motion over `t >= 0`.
pub struct NonlinearMotion {
    /// Pose at `t = 0`.
    pub start: Transform,
    /// Local pivot (center of mass) in shape space.
    pub local_center: Vec3,
    /// World translation per unit `t`.
    pub linear_velocity: Vec3,
    /// World axis scaled by radians per unit `t`.
    pub angular_velocity: Vec3,
}

impl NonlinearMotion {
    /// Creates a stationary motion at `start`.
    pub const fn stationary(start: Transform) -> Self {
        Self {
            start,
            local_center: Vec3::ZERO,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
        }
    }

    /// Validates that the start transform and velocity vectors are finite and well-formed.
    pub fn validate(&self) -> Result<()> {
        validation::transform("nonlinear_motion.start", self.start)?;
        validation::vec3("nonlinear_motion.local_center", self.local_center)?;
        validation::vec3("nonlinear_motion.linear_velocity", self.linear_velocity)?;
        validation::vec3("nonlinear_motion.angular_velocity", self.angular_velocity)
    }

    #[inline]
    pub(crate) fn into_raw(self) -> ffi::b3NonlinearMotion {
        ffi::b3NonlinearMotion {
            start: self.start.into_raw(),
            localCenter: self.local_center.into_raw(),
            linearVelocity: self.linear_velocity.into_raw(),
            angularVelocity: self.angular_velocity.into_raw(),
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Output from bilateral screw-motion conservative advancement.
pub struct NonlinearCastOutput {
    /// World hit point on shape A at `fraction`.
    pub point_a: Vec3,
    /// World hit point on shape B at `fraction`.
    pub point_b: Vec3,
    /// Local witness point in shape A's frame.
    pub local_point_a: Vec3,
    /// Local witness point in shape B's frame.
    pub local_point_b: Vec3,
    /// Outward unit normal on A in world space (pointing A -> B).
    pub normal_a: Vec3,
    /// Outward unit normal on B in world space (pointing B -> A, equal to `-normal_a`).
    pub normal_b: Vec3,
    /// Hit parameter in `[0, max_fraction]`.
    pub fraction: f32,
    /// Conservative advancement iteration count.
    pub iterations: i32,
    /// Packed voxel cell + face hit code when casting against a `VoxelData`, else `-1`.
    pub triangle_index: i32,
    /// Compound child index when casting against a compound, else `0`.
    pub child_index: i32,
    /// Whether the sweep struck the target within `max_fraction`.
    pub hit: bool,
}

impl NonlinearCastOutput {
    #[inline]
    pub(crate) fn from_raw(raw: ffi::b3NonlinearCastOutput) -> Self {
        Self {
            point_a: Vec3::from_raw(raw.pointA),
            point_b: Vec3::from_raw(raw.pointB),
            local_point_a: Vec3::from_raw(raw.localPointA),
            local_point_b: Vec3::from_raw(raw.localPointB),
            normal_a: Vec3::from_raw(raw.normalA),
            normal_b: Vec3::from_raw(raw.normalB),
            fraction: raw.fraction,
            iterations: raw.iterations,
            triangle_index: raw.triangleIndex,
            child_index: raw.childIndex,
            hit: raw.hit,
        }
    }
}

/// Borrowed shape descriptor for EPA-free [`shape_contact`] queries.
#[derive(Copy, Clone, Debug)]
pub enum ContactGeom<'a> {
    /// Sphere geometry.
    Sphere(&'a Sphere),
    /// Capsule geometry.
    Capsule(&'a Capsule),
    /// Axis-aligned box or rounded box (`half` inner half extents, `radius` border radius).
    Box {
        /// Inner half extents along local X/Y/Z.
        half: Vec3,
        /// Optional rounding radius (`0.0` for sharp cuboid).
        radius: f32,
    },
    /// Convex hull geometry.
    Hull(&'a Hull),
    /// Sparse 8x8x8-brick voxel grid geometry.
    Voxel(&'a VoxelData),
}

impl ContactGeom<'_> {
    fn validate(self) -> Result<()> {
        match self {
            ContactGeom::Sphere(s) => s.validate(),
            ContactGeom::Capsule(c) => c.validate(),
            ContactGeom::Box { half, radius } => {
                validation::nonnegative("contact_geom.box.half.x", half.x)?;
                validation::nonnegative("contact_geom.box.half.y", half.y)?;
                validation::nonnegative("contact_geom.box.half.z", half.z)?;
                validation::nonnegative("contact_geom.box.radius", radius)
            }
            ContactGeom::Hull(_) | ContactGeom::Voxel(_) => Ok(()),
        }
    }

    fn into_raw(self) -> ffi::b3ContactGeom {
        let zero_sphere = ffi::b3Sphere {
            center: Vec3::ZERO.into_raw(),
            radius: 0.0,
        };
        let zero_capsule = ffi::b3Capsule {
            center1: Vec3::ZERO.into_raw(),
            center2: Vec3::ZERO.into_raw(),
            radius: 0.0,
        };
        let mut raw = ffi::b3ContactGeom {
            type_: ffi::b3ContactGeomType_b3_contactGeomSphere,
            sphere: zero_sphere,
            capsule: zero_capsule,
            boxHalf: Vec3::ZERO.into_raw(),
            boxRadius: 0.0,
            hull: ptr::null(),
            voxel: ptr::null(),
        };
        match self {
            ContactGeom::Sphere(s) => {
                raw.type_ = ffi::b3ContactGeomType_b3_contactGeomSphere;
                raw.sphere = *s.raw();
            }
            ContactGeom::Capsule(c) => {
                raw.type_ = ffi::b3ContactGeomType_b3_contactGeomCapsule;
                raw.capsule = *c.raw();
            }
            ContactGeom::Box { half, radius } => {
                raw.type_ = ffi::b3ContactGeomType_b3_contactGeomBox;
                raw.boxHalf = half.into_raw();
                raw.boxRadius = radius;
            }
            ContactGeom::Hull(h) => {
                raw.type_ = ffi::b3ContactGeomType_b3_contactGeomHull;
                raw.hull = h.as_ptr();
            }
            ContactGeom::Voxel(v) => {
                raw.type_ = ffi::b3ContactGeomType_b3_contactGeomVoxel;
                raw.voxel = v.as_ptr();
            }
        }
        raw
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Output from [`shape_contact`]. `normal_a` points from A to B; `distance` is negative on overlap.
pub struct ShapeContactOutput {
    /// World witness point on A.
    pub point_a: Vec3,
    /// World witness point on B.
    pub point_b: Vec3,
    /// Unit outward normal on A (pointing A -> B).
    pub normal_a: Vec3,
    /// Signed separation distance (negative when penetrating).
    pub distance: f32,
    /// True when `distance <= max_distance`.
    pub hit: bool,
}

impl ShapeContactOutput {
    #[inline]
    pub(crate) fn from_raw(raw: ffi::b3ShapeContactOutput) -> Self {
        Self {
            point_a: Vec3::from_raw(raw.pointA),
            point_b: Vec3::from_raw(raw.pointB),
            normal_a: Vec3::from_raw(raw.normalA),
            distance: raw.distance,
            hit: raw.hit,
        }
    }
}

/// Evaluates `motion` at parameter `t >= 0` using exact exponential-map screw rotation.
pub fn get_nonlinear_transform(motion: NonlinearMotion, t: f32) -> Result<Transform> {
    callback_state::check_not_in_callback()?;
    motion.validate()?;
    validation::finite("nonlinear_transform.t", t)?;
    let _call = Foundation::enter_transient_call()?;
    let raw_motion = motion.into_raw();
    Ok(Transform::from_raw(unsafe {
        ffi::b3GetNonlinearTransform(&raw_motion, t)
    }))
}

/// Performs bilateral screw-motion conservative advancement between two convex shape proxies.
pub fn shape_cast_nonlinear_pair(
    proxy_a: &ShapeProxy,
    motion_a: NonlinearMotion,
    proxy_b: &ShapeProxy,
    motion_b: NonlinearMotion,
    max_fraction: f32,
    target_distance: f32,
    stop_at_penetration: bool,
) -> Result<NonlinearCastOutput> {
    callback_state::check_not_in_callback()?;
    motion_a.validate()?;
    motion_b.validate()?;
    validation::nonnegative("shape_cast_nonlinear.max_fraction", max_fraction)?;
    validation::nonnegative("shape_cast_nonlinear.target_distance", target_distance)?;
    let _call = Foundation::enter_transient_call()?;
    let input = ffi::b3NonlinearCastPairInput {
        proxyA: proxy_a.raw(),
        proxyB: proxy_b.raw(),
        motionA: motion_a.into_raw(),
        motionB: motion_b.into_raw(),
        maxFraction: max_fraction,
        targetDistance: target_distance,
        stopAtPenetration: stop_at_penetration,
    };
    Ok(NonlinearCastOutput::from_raw(unsafe {
        ffi::b3ShapeCastNonlinearPair(&input)
    }))
}

/// Performs bilateral screw-motion conservative advancement between a voxel grid (A)
/// and a convex shape proxy (B).
pub fn voxel_cast_nonlinear(
    data_a: &VoxelData,
    motion_a: NonlinearMotion,
    proxy_b: &ShapeProxy,
    motion_b: NonlinearMotion,
    max_fraction: f32,
    target_distance: f32,
    stop_at_penetration: bool,
) -> Result<NonlinearCastOutput> {
    callback_state::check_not_in_callback()?;
    motion_a.validate()?;
    motion_b.validate()?;
    validation::nonnegative("voxel_cast_nonlinear.max_fraction", max_fraction)?;
    validation::nonnegative("voxel_cast_nonlinear.target_distance", target_distance)?;
    let _call = Foundation::enter_transient_call()?;
    let raw_ma = motion_a.into_raw();
    let raw_mb = motion_b.into_raw();
    let raw_pb = proxy_b.raw();
    Ok(NonlinearCastOutput::from_raw(unsafe {
        ffi::b3VoxelCastNonlinear(
            data_a.as_ptr(),
            &raw_ma,
            &raw_pb,
            &raw_mb,
            max_fraction,
            target_distance,
            stop_at_penetration,
        )
    }))
}

/// Computes an EPA-free separated or deep-penetration contact between two geometries.
pub fn shape_contact(
    geom_a: ContactGeom<'_>,
    transform_a: Transform,
    geom_b: ContactGeom<'_>,
    transform_b: Transform,
    max_distance: f32,
) -> Result<ShapeContactOutput> {
    callback_state::check_not_in_callback()?;
    geom_a.validate()?;
    geom_b.validate()?;
    validation::transform("shape_contact.transform_a", transform_a)?;
    validation::transform("shape_contact.transform_b", transform_b)?;
    validation::finite("shape_contact.max_distance", max_distance)?;
    let _call = Foundation::enter_transient_call()?;
    let raw_a = geom_a.into_raw();
    let raw_b = geom_b.into_raw();
    Ok(ShapeContactOutput::from_raw(unsafe {
        ffi::b3ShapeContact(
            &raw_a,
            transform_a.into_raw(),
            &raw_b,
            transform_b.into_raw(),
            max_distance,
        )
    }))
}
