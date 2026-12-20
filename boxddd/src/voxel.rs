use crate::core::callback_state;
use crate::core::foundation::{Foundation, OrdinaryLease};
use crate::core::validation;
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::{Aabb, MassData, Transform, Vec3};
use boxddd_sys::ffi;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;

/// Configuration for creating a sparse `8x8x8`-brick [`VoxelData`] grid.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct VoxelDef {
    /// Local-space lower corner of interior cell `(0, 0, 0)`.
    pub origin: Vec3,
    /// Uniform cell edge length in meters (`> 0`).
    pub cell_size: f32,
    /// Interior cell count along X (`1..=B3_VOXEL_MAX_DIM`).
    pub cell_count_x: i32,
    /// Interior cell count along Y (`1..=B3_VOXEL_MAX_DIM`).
    pub cell_count_y: i32,
    /// Interior cell count along Z (`1..=B3_VOXEL_MAX_DIM`).
    pub cell_count_z: i32,
    /// Optional initial mixed-brick pool capacity hint (`0` = auto).
    pub initial_brick_capacity: i32,
}

impl Default for VoxelDef {
    fn default() -> Self {
        let raw = unsafe { ffi::b3DefaultVoxelDef() };
        Self {
            origin: Vec3::from_raw(raw.origin),
            cell_size: raw.cellSize,
            cell_count_x: raw.cellCountX,
            cell_count_y: raw.cellCountY,
            cell_count_z: raw.cellCountZ,
            initial_brick_capacity: raw.initialBrickCapacity,
        }
    }
}

impl VoxelDef {
    /// Creates a voxel definition with the given dimensions and cell size at origin `(0, 0, 0)`.
    pub fn new(cell_count_x: i32, cell_count_y: i32, cell_count_z: i32, cell_size: f32) -> Self {
        Self {
            cell_count_x,
            cell_count_y,
            cell_count_z,
            cell_size,
            ..Self::default()
        }
    }

    /// Sets the local-space origin of interior cell `(0, 0, 0)`.
    pub fn with_origin(mut self, origin: impl Into<Vec3>) -> Self {
        self.origin = origin.into();
        self
    }

    /// Sets an initial mixed-brick pool capacity hint (`0` = auto).
    pub fn with_initial_brick_capacity(mut self, capacity: i32) -> Self {
        self.initial_brick_capacity = capacity;
        self
    }

    /// Validates dimensions, cell size, origin, and capacity hint before crossing FFI.
    pub fn validate(&self) -> Result<()> {
        validation::vec3("voxel_def.origin", self.origin)?;
        validation::positive("voxel_def.cell_size", self.cell_size)?;
        let max_dim = ffi::B3_VOXEL_MAX_DIM as i32;
        for (name, dim) in [
            ("voxel_def.cell_count_x", self.cell_count_x),
            ("voxel_def.cell_count_y", self.cell_count_y),
            ("voxel_def.cell_count_z", self.cell_count_z),
        ] {
            if dim < 1 || dim > max_dim {
                return Err(validation::invalid(name, InvalidValueReason::OutOfRange));
            }
        }
        let total = (self.cell_count_x as u64)
            .saturating_mul(self.cell_count_y as u64)
            .saturating_mul(self.cell_count_z as u64);
        if total > ffi::B3_VOXEL_MAX_CELLS as u64 {
            return Err(validation::invalid(
                "voxel_def.total_cells",
                InvalidValueReason::OutOfRange,
            ));
        }
        if self.initial_brick_capacity < 0
            || self.initial_brick_capacity > (u16::MAX as i32 - 2)
        {
            return Err(validation::invalid(
                "voxel_def.initial_brick_capacity",
                InvalidValueReason::OutOfRange,
            ));
        }
        Ok(())
    }

    fn into_raw(self) -> ffi::b3VoxelDef {
        let mut raw = unsafe { ffi::b3DefaultVoxelDef() };
        raw.origin = self.origin.into_raw();
        raw.cellSize = self.cell_size;
        raw.cellCountX = self.cell_count_x;
        raw.cellCountY = self.cell_count_y;
        raw.cellCountZ = self.cell_count_z;
        raw.initialBrickCapacity = self.initial_brick_capacity;
        raw
    }
}

/// Single cell edit for [`VoxelData::set_cells`] and `World::set_voxel_cells`.
///
/// Coordinates accept the 1-cell halo range `[-1..=cell_count]`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct VoxelEdit {
    /// Cell X index (may be `-1` or `cell_count_x` for cross-chunk halo).
    pub x: i16,
    /// Cell Y index (may be `-1` or `cell_count_y` for cross-chunk halo).
    pub y: i16,
    /// Cell Z index (may be `-1` or `cell_count_z` for cross-chunk halo).
    pub z: i16,
    /// `0` = empty, non-zero = solid.
    pub solid: u8,
    /// Per-brick material index (`0` = default material).
    pub material: u8,
}

impl VoxelEdit {
    /// Creates a new voxel edit.
    pub const fn new(x: i16, y: i16, z: i16, solid: bool, material: u8) -> Self {
        Self {
            x,
            y,
            z,
            solid: solid as u8,
            material,
        }
    }
}

/// Axis-aligned half-open box `[x0, x1) x [y0, y1) x [z0, z1)` for [`VoxelData::fill_boxes`].
///
/// Coordinates are clamped to `[-1, cell_count + 1)`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct VoxelBox {
    /// Inclusive lower X coordinate.
    pub x0: i16,
    /// Inclusive lower Y coordinate.
    pub y0: i16,
    /// Inclusive lower Z coordinate.
    pub z0: i16,
    /// Exclusive upper X coordinate.
    pub x1: i16,
    /// Exclusive upper Y coordinate.
    pub y1: i16,
    /// Exclusive upper Z coordinate.
    pub z1: i16,
    /// `0` = empty, non-zero = solid.
    pub solid: u8,
    /// Reserved padding matching `b3VoxelBox`.
    pub pad: u8,
}

impl VoxelBox {
    /// Creates a new half-open voxel box edit.
    pub const fn new(min: [i16; 3], max: [i16; 3], solid: bool) -> Self {
        Self {
            x0: min[0],
            y0: min[1],
            z0: min[2],
            x1: max[0],
            y1: max[1],
            z1: max[2],
            solid: solid as u8,
            pad: 0,
        }
    }
}

/// Decoded voxel cell coordinates and face code from a packed `triangle_index`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VoxelHit {
    /// Interior cell X coordinate.
    pub x: i32,
    /// Interior cell Y coordinate.
    pub y: i32,
    /// Interior cell Z coordinate.
    pub z: i32,
    /// Face code (`0..=5` cardinal `+X,-X,+Y,-Y,+Z,-Z`, `6` convex edge, `7` corner/interior).
    pub face_code: u8,
}

/// Owned, atomically reference-counted sparse `8x8x8`-brick voxel grid allocated by Box3D.
///
/// Ownership is safe to transfer across threads (`Send`): callers can build voxel grids on a
/// worker thread and attach them to a `World` on its owning thread. Exclusive `&mut self` access
/// is required for direct mutation before attaching to a shape; live shapes are mutated via
/// `World::set_voxel_cells` (which copy-on-write detaches if shared across multiple shapes).
#[derive(Debug)]
pub struct VoxelData {
    inner: Option<VoxelDataInner>,
}

// Box3D's b3VoxelData is heap-allocated with atomic reference counts and no thread affinity.
// Direct writes require &mut self, and concurrent reads are documented thread-safe.
unsafe impl Send for VoxelData {}

#[derive(Debug)]
struct VoxelDataInner {
    raw: NonNull<ffi::b3VoxelData>,
    _foundation_lease: OrdinaryLease,
    _not_sync: PhantomData<Rc<()>>,
}

impl VoxelDataInner {
    fn destroy(self) {
        let owner = callback_state::RetainOnUnwind::new(self);
        unsafe { ffi::b3DestroyVoxelData(owner.raw.as_ptr()) };
        owner.finish();
    }
}

impl Drop for VoxelData {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            inner.destroy();
        }
    }
}

impl VoxelData {
    /// Creates an empty voxel grid matching `def`.
    pub fn new(def: &VoxelDef) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let foundation_lease = Foundation::get()?.acquire_ordinary()?;
        def.validate()?;
        let raw_def = def.into_raw();
        let ptr = unsafe { ffi::b3CreateVoxelData(&raw_def) };
        let raw = NonNull::new(ptr).ok_or(Error::NativeFailure)?;
        Ok(Self {
            inner: Some(VoxelDataInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_sync: PhantomData,
            }),
        })
    }

    /// Deep-clones this voxel grid into an independent allocation.
    pub fn clone_data(&self) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let foundation_lease = Foundation::get()?.acquire_ordinary()?;
        let ptr = unsafe { ffi::b3CloneVoxelData(self.as_ptr()) };
        let raw = NonNull::new(ptr).ok_or(Error::NativeFailure)?;
        Ok(Self {
            inner: Some(VoxelDataInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_sync: PhantomData,
            }),
        })
    }

    /// Retains an additional reference to this voxel grid without copying.
    ///
    /// Mutating either handle via [`Self::set_cells`] / [`Self::fill_box`] or
    /// attaching to a shape mutated via `World::set_voxel_cells` detaches
    /// copy-on-write when `refCount > 1`.
    pub fn share(&self) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let foundation_lease = Foundation::get()?.acquire_ordinary()?;
        let ptr = unsafe { ffi::b3ShareVoxelData(self.as_ptr().cast_mut()) };
        let raw = NonNull::new(ptr).ok_or(Error::NativeFailure)?;
        Ok(Self {
            inner: Some(VoxelDataInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_sync: PhantomData,
            }),
        })
    }

    /// Returns whether more than one handle or live shape references this voxel grid.
    #[inline]
    pub fn is_shared(&self) -> bool {
        unsafe { ffi::b3VoxelData_IsShared(self.as_ptr()) }
    }

    /// Applies a batch of cell edits (accepts halo coordinates `[-1..=cell_count]`).
    pub fn set_cells(&mut self, edits: &[VoxelEdit]) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let count = i32::try_from(edits.len())
            .map_err(|_| validation::invalid("voxel.edits", InvalidValueReason::OutOfRange))?;
        if count == 0 {
            return Ok(());
        }
        if self.is_shared() {
            *self = self.clone_data()?;
        }
        let raw_edits = edits_as_raw_slice(edits);
        unsafe { ffi::b3VoxelData_SetCells(self.as_mut_ptr(), raw_edits.as_ptr(), count) };
        Ok(())
    }

    /// Fills a half-open box `[min[0], max[0]) x [min[1], max[1]) x [min[2], max[2])`
    /// clamped to `[-1, cell_count + 1)`.
    pub fn fill_box(&mut self, min: [i32; 3], max: [i32; 3], solid: bool) -> Result<()> {
        callback_state::check_not_in_callback()?;
        if self.is_shared() {
            *self = self.clone_data()?;
        }
        unsafe {
            ffi::b3VoxelData_FillBox(
                self.as_mut_ptr(),
                min[0],
                min[1],
                min[2],
                max[0],
                max[1],
                max[2],
                solid,
            );
        }
        Ok(())
    }

    /// Fills a batch of half-open boxes, updating brick flags and `tightLocalAABB` once.
    ///
    /// Copy-on-write detaches once if [`Self::is_shared`] is true.
    pub fn fill_boxes(&mut self, boxes: &[VoxelBox]) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let count = i32::try_from(boxes.len())
            .map_err(|_| validation::invalid("voxel.boxes", InvalidValueReason::OutOfRange))?;
        if count == 0 {
            return Ok(());
        }
        if self.is_shared() {
            *self = self.clone_data()?;
        }
        let raw_boxes = boxes_as_raw_slice(boxes);
        unsafe { ffi::b3VoxelData_FillBoxes(self.as_mut_ptr(), raw_boxes.as_ptr(), count) };
        Ok(())
    }

    /// Returns whether cell `(x, y, z)` is solid (accepts halo `[-1..=cell_count]`).
    #[inline]
    pub fn get_cell(&self, x: i32, y: i32, z: i32) -> bool {
        unsafe { ffi::b3VoxelData_GetCell(self.as_ptr(), x, y, z) }
    }

    /// Returns the 6-bit exposed face mask (`+X=0x01, -X=0x02, +Y=0x04, -Y=0x08, +Z=0x10, -Z=0x20`).
    #[inline]
    pub fn exposed_faces(&self, x: i32, y: i32, z: i32) -> u8 {
        unsafe { ffi::b3VoxelData_GetExposedFaces(self.as_ptr(), x, y, z) }
    }

    /// Packs interior cell coordinates and face code into a non-negative `triangle_index`.
    #[inline]
    pub fn pack_hit(&self, x: i32, y: i32, z: i32, face_code: u8) -> Option<i32> {
        pack_voxel_hit_raw(self.as_ptr(), x, y, z, face_code)
    }

    /// Unpacks a `triangle_index` produced by [`Self::pack_hit`].
    #[inline]
    pub fn unpack_hit(&self, triangle_index: i32) -> Option<VoxelHit> {
        unpack_voxel_hit_raw(self.as_ptr(), triangle_index)
    }

    /// Returns the number of solid interior cells.
    #[inline]
    pub fn solid_cell_count(&self) -> i32 {
        unsafe { self.as_ptr().as_ref() }.map_or(0, |d| d.solidCellCount)
    }

    /// Returns the number of allocated mixed bricks currently in the pool.
    #[inline]
    pub fn brick_pool_count(&self) -> i32 {
        unsafe { self.as_ptr().as_ref() }.map_or(0, |d| d.brickPoolCount)
    }

    /// Returns the interior grid dimensions `[x, y, z]`.
    #[inline]
    pub fn cell_counts(&self) -> [i32; 3] {
        unsafe { self.as_ptr().as_ref() }.map_or([0; 3], |d| [d.cellCountX, d.cellCountY, d.cellCountZ])
    }

    /// Returns the uniform cell edge length in meters.
    #[inline]
    pub fn cell_size(&self) -> f32 {
        unsafe { self.as_ptr().as_ref() }.map_or(0.0, |d| d.cellSize)
    }

    /// Returns the local-space origin of interior cell `(0, 0, 0)`.
    #[inline]
    pub fn origin(&self) -> Vec3 {
        unsafe { self.as_ptr().as_ref() }.map_or(Vec3::ZERO, |d| Vec3::from_raw(d.origin))
    }

    /// Returns the tight local-space AABB enclosing all solid interior cells.
    #[inline]
    pub fn local_aabb(&self) -> Aabb {
        unsafe { self.as_ptr().as_ref() }.map_or(
            Aabb {
                lower_bound: Vec3::ZERO,
                upper_bound: Vec3::ZERO,
            },
            |d| Aabb::from_raw(d.tightLocalAABB),
        )
    }

    /// Computes exact analytical mass, center of mass, and full 3x3 inertia tensor.
    pub fn compute_mass(&self, density: f32) -> Result<MassData> {
        validation::nonnegative("voxel.density", density)?;
        Ok(MassData::from_raw(unsafe {
            ffi::b3ComputeVoxelMass(self.as_ptr(), density)
        }))
    }

    /// Computes the world/local AABB of this voxel grid under `transform`.
    pub fn compute_aabb(&self, transform: Transform) -> Result<Aabb> {
        transform.validate()?;
        Ok(Aabb::from_raw(unsafe {
            ffi::b3ComputeVoxelAABB(self.as_ptr(), transform.into_raw())
        }))
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *const ffi::b3VoxelData {
        self.inner
            .as_ref()
            .expect("live VoxelData always holds a native pointer")
            .raw
            .as_ptr()
    }

    #[inline]
    pub(crate) fn as_mut_ptr(&mut self) -> *mut ffi::b3VoxelData {
        self.inner
            .as_ref()
            .expect("live VoxelData always holds a native pointer")
            .raw
            .as_ptr()
    }
}

/// Read-only borrowed view of the voxel grid attached to a live shape.
#[derive(Copy, Clone, Debug)]
pub struct ShapeVoxelData<'a> {
    raw: &'a ffi::b3VoxelData,
}

impl<'a> ShapeVoxelData<'a> {
    #[inline]
    pub(crate) fn from_raw(raw: &'a ffi::b3VoxelData) -> Self {
        Self { raw }
    }

    /// Returns whether cell `(x, y, z)` is solid (accepts halo `[-1..=cell_count]`).
    #[inline]
    pub fn get_cell(&self, x: i32, y: i32, z: i32) -> bool {
        unsafe { ffi::b3VoxelData_GetCell(self.raw, x, y, z) }
    }

    /// Returns the 6-bit exposed face mask for interior cell `(x, y, z)`.
    #[inline]
    pub fn exposed_faces(&self, x: i32, y: i32, z: i32) -> u8 {
        unsafe { ffi::b3VoxelData_GetExposedFaces(self.raw, x, y, z) }
    }

    /// Packs interior cell coordinates and face code into a non-negative `triangle_index`.
    #[inline]
    pub fn pack_hit(&self, x: i32, y: i32, z: i32, face_code: u8) -> Option<i32> {
        pack_voxel_hit_raw(self.raw, x, y, z, face_code)
    }

    /// Unpacks a `triangle_index` produced by `b3PackVoxelHit`.
    #[inline]
    pub fn unpack_hit(&self, triangle_index: i32) -> Option<VoxelHit> {
        unpack_voxel_hit_raw(self.raw, triangle_index)
    }

    /// Returns the number of solid interior cells.
    #[inline]
    pub fn solid_cell_count(&self) -> i32 {
        self.raw.solidCellCount
    }

    /// Returns the number of allocated mixed bricks in the pool.
    #[inline]
    pub fn brick_pool_count(&self) -> i32 {
        self.raw.brickPoolCount
    }

    /// Returns the interior grid dimensions `[x, y, z]`.
    #[inline]
    pub fn cell_counts(&self) -> [i32; 3] {
        [
            self.raw.cellCountX,
            self.raw.cellCountY,
            self.raw.cellCountZ,
        ]
    }

    /// Returns the uniform cell edge length in meters.
    #[inline]
    pub fn cell_size(&self) -> f32 {
        self.raw.cellSize
    }

    /// Returns the local-space origin of interior cell `(0, 0, 0)`.
    #[inline]
    pub fn origin(&self) -> Vec3 {
        Vec3::from_raw(self.raw.origin)
    }

    /// Returns the tight local-space AABB enclosing all solid interior cells.
    #[inline]
    pub fn local_aabb(&self) -> Aabb {
        Aabb::from_raw(self.raw.tightLocalAABB)
    }

    /// Deep-clones this shape's voxel data into an independent [`VoxelData`].
    pub fn clone_data(&self) -> Result<VoxelData> {
        callback_state::check_not_in_callback()?;
        let foundation_lease = Foundation::get()?.acquire_ordinary()?;
        let ptr = unsafe { ffi::b3CloneVoxelData(self.raw) };
        let raw = NonNull::new(ptr).ok_or(Error::NativeFailure)?;
        Ok(VoxelData {
            inner: Some(VoxelDataInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_sync: PhantomData,
            }),
        })
    }

    /// Computes exact analytical mass, center of mass, and full 3x3 inertia tensor.
    pub fn compute_mass(&self, density: f32) -> Result<MassData> {
        validation::nonnegative("voxel.density", density)?;
        Ok(MassData::from_raw(unsafe {
            ffi::b3ComputeVoxelMass(self.raw, density)
        }))
    }

    /// Computes the AABB of this voxel grid under `transform`.
    pub fn compute_aabb(&self, transform: Transform) -> Result<Aabb> {
        transform.validate()?;
        Ok(Aabb::from_raw(unsafe {
            ffi::b3ComputeVoxelAABB(self.raw, transform.into_raw())
        }))
    }
}

/// Packs interior cell coordinates and face code into a non-negative `triangle_index`.
#[inline]
pub fn pack_voxel_hit(data: &VoxelData, x: i32, y: i32, z: i32, face_code: u8) -> Option<i32> {
    data.pack_hit(x, y, z, face_code)
}

/// Unpacks a `triangle_index` produced by [`pack_voxel_hit`].
#[inline]
pub fn unpack_voxel_hit(data: &VoxelData, triangle_index: i32) -> Option<VoxelHit> {
    data.unpack_hit(triangle_index)
}

#[inline]
fn pack_voxel_hit_raw(
    data: *const ffi::b3VoxelData,
    x: i32,
    y: i32,
    z: i32,
    face_code: u8,
) -> Option<i32> {
    let packed = unsafe { ffi::b3PackVoxelHit(data, x, y, z, face_code as i32) };
    (packed >= 0).then_some(packed)
}

#[inline]
fn unpack_voxel_hit_raw(data: *const ffi::b3VoxelData, triangle_index: i32) -> Option<VoxelHit> {
    let mut x = 0;
    let mut y = 0;
    let mut z = 0;
    let mut face_code = 0;
    let ok =
        unsafe { ffi::b3UnpackVoxelHit(data, triangle_index, &mut x, &mut y, &mut z, &mut face_code) };
    ok.then_some(VoxelHit {
        x,
        y,
        z,
        face_code: face_code as u8,
    })
}

#[inline]
pub(crate) fn edits_as_raw_slice(edits: &[VoxelEdit]) -> &[ffi::b3VoxelEdit] {
    const _: () = {
        assert!(std::mem::size_of::<VoxelEdit>() == std::mem::size_of::<ffi::b3VoxelEdit>());
        assert!(std::mem::align_of::<VoxelEdit>() == std::mem::align_of::<ffi::b3VoxelEdit>());
    };
    unsafe { std::slice::from_raw_parts(edits.as_ptr().cast::<ffi::b3VoxelEdit>(), edits.len()) }
}

#[inline]
fn boxes_as_raw_slice(boxes: &[VoxelBox]) -> &[ffi::b3VoxelBox] {
    const _: () = {
        assert!(std::mem::size_of::<VoxelBox>() == std::mem::size_of::<ffi::b3VoxelBox>());
        assert!(std::mem::align_of::<VoxelBox>() == std::mem::align_of::<ffi::b3VoxelBox>());
    };
    unsafe { std::slice::from_raw_parts(boxes.as_ptr().cast::<ffi::b3VoxelBox>(), boxes.len()) }
}
