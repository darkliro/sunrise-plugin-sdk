//! Geometry capability: the coordinate types plus the arithmetic and hit tests
//! that plugins otherwise re-implement around them.
//!
//! The value types live in [`crate::spatial`] and are re-exported here so that
//! the capability has one module path a taxonomy can cite:
//! [`Location`], [`Vec3`], [`BlockPos`] and [`ChunkPos`]. The additions below are
//! the parts Bukkit's `Location`/`Vector` have and the SDK did not: vector
//! arithmetic, location offsets, and an axis-aligned box with a ray intersection
//! that reports the face it entered.
//!
//! Nothing here is a host call: every function is pure, so it is usable from a
//! plugin on any host.

use crate::block_data::BlockFace;

pub use crate::spatial::{BlockPos, ChunkPos, Location, Vec3};

impl std::fmt::Display for BlockPos {
    /// Diagnostic form used by logs and error messages: `(x, y, z)`.
    ///
    /// This is not a wire format; use the struct's fields for serialisation.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

impl Vec3 {
    /// The length of this vector.
    pub fn length(self) -> f64 {
        self.distance_squared(Vec3::default()).sqrt()
    }

    /// The dot product with `other`.
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// The cross product with `other`.
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// A unit vector in the same direction, or `None` for a zero, NaN or
    /// infinite vector.
    pub fn normalized(self) -> Option<Self> {
        let length = self.length();
        if !length.is_finite() || length == 0.0 {
            return None;
        }
        Some(Self::new(
            self.x / length,
            self.y / length,
            self.z / length,
        ))
    }

    /// The horizontal (X/Z) distance to `other`.
    pub fn horizontal_distance(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dz = self.z - other.z;
        (dx * dx + dz * dz).sqrt()
    }
}

impl Location {
    /// This location moved by `(dx, dy, dz)`, keeping world and rotation.
    pub fn offset(self, dx: f64, dy: f64, dz: f64) -> Self {
        Self::new(
            self.world,
            self.x + dx,
            self.y + dy,
            self.z + dz,
            self.yaw,
            self.pitch,
        )
    }

    /// This location plus `vector`, keeping world and rotation.
    pub fn add_vector(self, vector: Vec3) -> Self {
        self.offset(vector.x, vector.y, vector.z)
    }

    /// This location minus `vector`, keeping world and rotation.
    pub fn subtract_vector(self, vector: Vec3) -> Self {
        self.offset(-vector.x, -vector.y, -vector.z)
    }

    /// Replaces yaw and pitch.
    pub fn with_rotation(self, yaw: f32, pitch: f32) -> Self {
        Self::new(self.world, self.x, self.y, self.z, yaw, pitch)
    }
}

impl std::ops::Add<Vec3> for Location {
    type Output = Self;

    fn add(self, vector: Vec3) -> Self {
        self.add_vector(vector)
    }
}

impl std::ops::Sub<Vec3> for Location {
    type Output = Self;

    fn sub(self, vector: Vec3) -> Self {
        self.subtract_vector(vector)
    }
}

/// An axis-aligned box in world coordinates.
///
/// `new` orders the corners, so a caller that passes max-then-min still gets a
/// valid box. All coordinates must be finite.
///
/// ```
/// use sunrise_plugin_sdk::block_data::BlockFace;
/// use sunrise_plugin_sdk::geometry::{Aabb, Vec3};
///
/// let body = Aabb::from_half_extents(Vec3::new(5.0, 0.0, 0.0), 0.5, 0.5, 0.5)
///     .expect("finite box");
/// let hit = body
///     .ray_intersection(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 10.0)
///     .expect("ray hits the box");
/// assert_eq!(hit.face, BlockFace::West);
/// assert!((hit.distance - 4.5).abs() < 1e-9);
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

/// Where a ray entered an [`Aabb`].
#[derive(Copy, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AabbHit {
    /// Distance along the unit direction, in blocks.
    pub distance: f64,
    /// The face the ray entered through, or [`BlockFace::Self_`] when the origin
    /// is already inside the box.
    pub face: BlockFace,
}

impl Aabb {
    /// Builds a box, ordering the two corners. Returns `None` when any
    /// coordinate is not finite.
    pub fn new(a: Vec3, b: Vec3) -> Option<Self> {
        let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
        if !finite(a) || !finite(b) {
            return None;
        }
        Some(Self {
            min: Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            max: Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        })
    }

    /// A box around `center` with the given half extents.
    pub fn from_half_extents(center: Vec3, half_x: f64, half_y: f64, half_z: f64) -> Option<Self> {
        Self::new(
            Vec3::new(center.x - half_x, center.y - half_y, center.z - half_z),
            Vec3::new(center.x + half_x, center.y + half_y, center.z + half_z),
        )
    }

    pub fn contains(&self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
            && point.z >= self.min.z
            && point.z <= self.max.z
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// Slab test against a ray.
    ///
    /// `direction` must be normalized (see [`Vec3::normalized`]); `max_distance`
    /// bounds the ray. Returns the entry distance and face, or `None` when the
    /// ray misses or the box is beyond `max_distance`.
    pub fn ray_intersection(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f64,
    ) -> Option<AabbHit> {
        if !origin.x.is_finite()
            || !origin.y.is_finite()
            || !origin.z.is_finite()
            || !direction.x.is_finite()
            || !direction.y.is_finite()
            || !direction.z.is_finite()
            || !max_distance.is_finite()
            || max_distance < 0.0
        {
            return None;
        }

        let mut t_enter = 0.0_f64;
        let mut t_exit = max_distance;
        let mut face = BlockFace::Self_;
        let mut inside = true;

        let axes = [
            (origin.x, direction.x, self.min.x, self.max.x),
            (origin.y, direction.y, self.min.y, self.max.y),
            (origin.z, direction.z, self.min.z, self.max.z),
        ];

        for (axis, (origin, direction, min, max)) in axes.into_iter().enumerate() {
            if direction.abs() <= f64::EPSILON {
                if origin < min || origin > max {
                    return None;
                }
                continue;
            }
            inside = false;
            let (near, far) = if direction > 0.0 {
                ((min - origin) / direction, (max - origin) / direction)
            } else {
                ((max - origin) / direction, (min - origin) / direction)
            };

            if near > t_enter {
                t_enter = near;
                face = match axis {
                    0 if direction > 0.0 => BlockFace::West,
                    0 => BlockFace::East,
                    1 if direction > 0.0 => BlockFace::Down,
                    1 => BlockFace::Up,
                    2 if direction > 0.0 => BlockFace::North,
                    _ => BlockFace::South,
                };
            }
            if far < t_exit {
                t_exit = far;
            }
            if t_enter > t_exit {
                return None;
            }
        }

        if t_enter > max_distance {
            return None;
        }
        // The origin is inside every slab, so there is no entry face.
        if inside {
            face = BlockFace::Self_;
        }
        Some(AabbHit {
            distance: t_enter,
            face,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::identity::WorldId;

    #[test]
    fn block_pos_display_is_diagnostic() {
        assert_eq!(BlockPos::new(1, -2, 3).to_string(), "(1, -2, 3)");
        assert_eq!(format!("{}", BlockPos::default()), "(0, 0, 0)");
    }

    #[test]
    fn vec3_arithmetic() {
        let a = Vec3::new(3.0, 4.0, 0.0);
        let b = Vec3::new(0.0, 7.0, 0.0);

        assert_eq!(a.length(), 5.0);
        assert_eq!(a.dot(Vec3::new(1.0, 2.0, 3.0)), 11.0);
        let cross = Vec3::new(1.0, 0.0, 0.0).cross(Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(cross, Vec3::new(0.0, 0.0, 1.0));

        let unit = a.normalized();
        assert!(matches!(unit, Some(v) if (v.length() - 1.0).abs() < 1e-12));
        assert!(Vec3::default().normalized().is_none());
        assert!(Vec3::new(f64::NAN, 0.0, 0.0).normalized().is_none());
        assert_eq!(a.horizontal_distance(b), 3.0);
    }

    #[test]
    fn location_offsets_keep_world_and_rotation() -> SdkResult<()> {
        let world = WorldId::new("Overworld")?;
        let loc = Location::new(world.clone(), 1.0, 64.0, -2.0, 90.0, -15.0);

        assert_eq!(
            loc.clone().offset(0.5, 1.0, -0.5),
            Location::new(world.clone(), 1.5, 65.0, -2.5, 90.0, -15.0)
        );
        assert_eq!(
            loc.clone().add_vector(Vec3::new(2.0, 3.0, 4.0)),
            Location::new(world.clone(), 3.0, 67.0, 2.0, 90.0, -15.0)
        );
        assert_eq!(
            loc.clone().subtract_vector(Vec3::new(2.0, 3.0, 4.0)),
            Location::new(world.clone(), -1.0, 61.0, -6.0, 90.0, -15.0)
        );
        assert_eq!(
            loc.clone() + Vec3::new(2.0, 3.0, 4.0),
            Location::new(world.clone(), 3.0, 67.0, 2.0, 90.0, -15.0)
        );
        assert_eq!(
            loc.clone() - Vec3::new(2.0, 3.0, 4.0),
            Location::new(world.clone(), -1.0, 61.0, -6.0, 90.0, -15.0)
        );
        assert_eq!(loc.clone().with_rotation(0.0, 45.0).yaw, 0.0);
        assert_eq!(loc.with_rotation(0.0, 45.0).pitch, 45.0);
        Ok(())
    }

    #[test]
    fn aabb_contains_intersects_and_orders_corners() {
        let a = Aabb::new(Vec3::new(2.0, 2.0, 2.0), Vec3::new(0.0, 0.0, 0.0));
        let Some(a) = a else {
            panic!("finite corners must build a box");
        };
        assert_eq!(a.min, Vec3::default());
        assert_eq!(a.max, Vec3::new(2.0, 2.0, 2.0));
        assert!(a.contains(Vec3::new(1.0, 1.0, 1.0)));
        assert!(!a.contains(Vec3::new(3.0, 1.0, 1.0)));

        let b = Aabb::new(Vec3::new(1.0, 1.0, 1.0), Vec3::new(3.0, 3.0, 3.0));
        assert!(b.is_some_and(|b| a.intersects(&b)));
        let far = Aabb::new(Vec3::new(5.0, 5.0, 5.0), Vec3::new(6.0, 6.0, 6.0));
        assert!(far.is_some_and(|f| !a.intersects(&f)));

        assert!(Aabb::new(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::default()).is_none());
    }

    #[test]
    fn aabb_ray_reports_entry_face_and_distance() {
        let Some(entity) = Aabb::from_half_extents(Vec3::new(5.0, 64.9, 0.0), 0.3, 0.9, 0.3) else {
            panic!("finite box");
        };

        // From the west, moving east: the ray enters through the west face.
        let hit = entity.ray_intersection(
            Vec3::new(0.0, 64.9, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            10.0,
        );
        let Some(hit) = hit else {
            panic!("expected a hit");
        };
        assert_eq!(hit.face, BlockFace::West);
        assert!((hit.distance - 4.7).abs() < 1e-9);

        // From above, moving down: the ray enters through the up face.
        let hit = entity.ray_intersection(
            Vec3::new(5.0, 70.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            10.0,
        );
        let Some(hit) = hit else {
            panic!("expected a hit");
        };
        assert_eq!(hit.face, BlockFace::Up);
        assert!((hit.distance - 4.2).abs() < 1e-9);

        // A miss, and a hit beyond the distance cap.
        assert!(
            entity
                .ray_intersection(Vec3::new(0.0, 64.9, 10.0), Vec3::new(1.0, 0.0, 0.0), 10.0)
                .is_none()
        );
        assert!(
            entity
                .ray_intersection(Vec3::new(0.0, 64.9, 0.0), Vec3::new(1.0, 0.0, 0.0), 1.0)
                .is_none()
        );

        // An origin inside the box has no entry face.
        let hit = entity.ray_intersection(
            Vec3::new(5.0, 64.9, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            10.0,
        );
        assert!(matches!(hit, Some(hit) if hit.face == BlockFace::Self_ && hit.distance == 0.0));
    }
}
