//! Transforms of bones.
use std::array::from_fn;

pub type Vec3 = [f32; 3];
/// `x, y, z, w`
pub type Quat = [f32; 4];

/// Relative to the parent bone. A point is scaled, then rotated, then moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    /// `child`, as seen by the parent of `self`.
    #[must_use]
    pub fn then(&self, child: &Self) -> Self {
        let [x, y, z, _] = self.rotation;
        let axis = [x, y, z];
        let point = self.scale_vec(child.position);
        let t = cross(axis, point).map(|v| v * 2.0);
        let u = cross(axis, t);
        let [px, py, pz] = point;
        let [tx, ty, tz] = t.map(|v| v * self.rotation[3]);
        let [ux, uy, uz] = u;
        let [x, y, z] = self.position;
        Self {
            position: [x + px + tx + ux, y + py + ty + uy, z + pz + tz + uz],
            rotation: multiply(self.rotation, child.rotation),
            scale: self.scale_vec(child.scale),
        }
    }

    /// `child` for [`Self::then`], so that the result is `world`.
    #[must_use]
    pub fn difference(&self, world: &Self) -> Self {
        let [x, y, z, w] = self.rotation;
        let back = Self {
            rotation: [-x, -y, -z, w],
            ..Self::IDENTITY
        };
        let [x, y, z] = self.position;
        let [wx, wy, wz] = world.position;
        let moved = Self {
            position: [wx - x, wy - y, wz - z],
            ..*world
        };
        let Self {
            position: [x, y, z],
            rotation,
            scale: [a, b, c],
        } = back.then(&moved);
        let [sx, sy, sz] = self.scale;
        Self {
            position: [x / sx, y / sy, z / sz],
            rotation,
            scale: [a / sx, b / sy, c / sz],
        }
    }

    /// No number is infinite or NaN.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        // Any of them makes the sum infinite or NaN.
        let sum = |numbers: &[f32]| numbers.iter().sum::<f32>();
        (sum(&self.position) + sum(&self.rotation) + sum(&self.scale)).is_finite()
    }

    fn scale_vec(&self, [x, y, z]: Vec3) -> Vec3 {
        let [sx, sy, sz] = self.scale;
        [x * sx, y * sy, z * sz]
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// In pairs, so that it uses SIMD: one number after the other is 1.4 times slower.
#[inline]
#[must_use]
pub fn dot([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> f32 {
    (ax * bx + az * bz) + (ay * by + aw * bw)
}

#[inline]
#[must_use]
#[expect(clippy::indexing_slicing, reason = "`from_fn` only gives `i < N`")]
pub fn lerp<const N: usize>(a: [f32; N], b: [f32; N], part: f32) -> [f32; N] {
    from_fn(|i| a[i] + (b[i] - a[i]) * part)
}

/// Between two rotations, the short way.
#[inline]
#[must_use]
pub fn nlerp(a: Quat, b: Quat, part: f32) -> Quat {
    // Both signs are the same rotation. With the other one, this would go through zero.
    let sign = if dot(a, b) < 0.0 { -1.0 } else { 1.0 };
    normalize(lerp(a, b.map(|v| v * sign), part))
}

/// With the length 1. No rotation if the length is zero or not a number.
#[inline]
#[must_use]
pub fn normalize(q: Quat) -> Quat {
    let length = dot(q, q).sqrt();
    match length > 1.0e-6 && length.is_finite() {
        true => q.map(|v| v / length),
        false => Transform::IDENTITY.rotation,
    }
}

/// Angles in radians, applied in the order X, Y, Z. (`Rz * Ry * Rx`)
#[must_use]
pub fn quat_from_euler_xyz([x, y, z]: Vec3) -> Quat {
    let (sx, cx) = (x * 0.5).sin_cos();
    let (sy, cy) = (y * 0.5).sin_cos();
    let (sz, cz) = (z * 0.5).sin_cos();
    [
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
        cx * cy * cz + sx * sy * sz,
    ]
}

fn multiply([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> Quat {
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn cross([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

    fn assert_near<const N: usize>(a: [f32; N], b: [f32; N]) {
        let is_near = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0e-5);
        assert!(is_near, "{a:?} != {b:?}");
    }

    #[test]
    fn a_child_follows_its_parent() {
        let parent = Transform {
            position: [0.0, 0.0, 10.0],
            rotation: [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2], // a quarter turn to the left
            scale: [2.0; 3],
        };
        let child = Transform {
            position: [1.0, 0.0, 0.0],
            ..Transform::IDENTITY
        };
        let world = parent.then(&child);
        assert_near(world.position, [0.0, 2.0, 10.0]);
        assert_near(world.rotation, parent.rotation);
        assert_eq!(world.scale, [2.0; 3]);

        let back = parent.difference(&world);
        assert_near(back.position, child.position);
        assert_near(back.rotation, child.rotation);
        assert_eq!(back.scale, child.scale);
    }

    #[test]
    fn the_short_way_between_rotations() {
        let a = [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2];
        assert_near(nlerp(a, a.map(|v| -v), 0.5), a);
        assert_eq!(normalize([0.0; 4]), Transform::IDENTITY.rotation);
        assert_eq!(normalize([f32::NAN; 4]), Transform::IDENTITY.rotation);
    }

    #[test]
    fn euler_angles_apply_x_first() {
        // qz * qx = (c + s k)(c + s i) = c² + cs i + s² j + cs k
        let q = quat_from_euler_xyz([FRAC_PI_2, 0.0, FRAC_PI_2]);
        assert_near(q, [0.5; 4]);
        let x = quat_from_euler_xyz([FRAC_PI_2, 0.0, 0.0]);
        let z = quat_from_euler_xyz([0.0, 0.0, FRAC_PI_2]);
        assert_near(multiply(z, x), q);
    }
}
