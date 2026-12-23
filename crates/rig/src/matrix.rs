//! Matrices and Euler angles for scenes of 3D programs.
//!
//! `f64`, because long chains of transforms are multiplied.
use crate::math::{Quat, Transform};
use std::ops::Mul;
use stdx::num::narrow;

/// Affine: `v' = M * v`. Row-major, with the translation in the last column.
///
/// The row `0 0 0 1` is left out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4([[f64; 4]; 3]);

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat4 {
    pub const IDENTITY: Self = Self::scale([1.0; 3]);

    #[must_use]
    pub const fn translation([x, y, z]: [f64; 3]) -> Self {
        Self([[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]])
    }

    #[must_use]
    pub const fn scale([x, y, z]: [f64; 3]) -> Self {
        Self([[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, z, 0.0]])
    }

    /// From a row-major 3x3 matrix.
    #[must_use]
    pub fn rotation(rows: [[f64; 3]; 3]) -> Self {
        Self(rows.map(|[a, b, c]| [a, b, c, 0.0]))
    }

    #[must_use]
    pub fn from_quat(rotation: [f64; 4]) -> Self {
        let [x, y, z, w] = unit(rotation);
        Self::rotation([
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * w),
                2.0 * (x * z + y * w),
            ],
            [
                2.0 * (x * y + z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * w),
            ],
            [
                2.0 * (x * z - y * w),
                2.0 * (y * z + x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ])
    }

    /// Angles in degrees. `order` is the `RotationOrder` of FBX:
    /// 0 = XYZ (X first: `Rz * Ry * Rx`), 1 = XZY, 2 = YZX, 3 = YXZ, 4 = ZXY, 5 = ZYX.
    #[must_use]
    pub fn from_euler([x, y, z]: [f64; 3], order: i64) -> Self {
        let (sx, cx) = x.to_radians().sin_cos();
        let (sy, cy) = y.to_radians().sin_cos();
        let (sz, cz) = z.to_radians().sin_cos();
        let x = Self::rotation([[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]]);
        let y = Self::rotation([[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]]);
        let z = Self::rotation([[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]]);
        match order {
            1 => y * z * x,
            2 => x * z * y,
            3 => z * x * y,
            4 => y * x * z,
            5 => x * y * z,
            _ => z * y * x,
        }
    }

    /// Position, rotation (`x, y, z, w`) and scale. A shear is lost.
    #[must_use]
    pub fn decompose(&self) -> ([f64; 3], [f64; 4], [f64; 3]) {
        let [r0, r1, r2] = self.0;
        let [a, b, c, x] = r0;
        let [d, e, f, y] = r1;
        let [g, h, i, z] = r2;
        let length = |a: f64, b: f64, c: f64| (a * a + b * b + c * c).sqrt();
        let sign = if self.determinant() < 0.0 { -1.0 } else { 1.0 };
        let scale = [sign * length(a, d, g), length(b, e, h), length(c, f, i)];
        let [sx, sy, sz] = scale.map(|s| match s.abs() > f64::EPSILON {
            true => 1.0 / s,
            false => 0.0,
        });
        let rotation = [
            [a * sx, b * sy, c * sz],
            [d * sx, e * sy, f * sz],
            [g * sx, h * sy, i * sz],
        ];
        ([x, y, z], quat_of(rotation), scale)
    }

    fn determinant(&self) -> f64 {
        let [[a, b, c, _], [d, e, f, _], [g, h, i, _]] = self.0;
        a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    }

    /// The identity if there is no inverse.
    #[must_use]
    pub fn inverse(&self) -> Self {
        let determinant = self.determinant();
        if determinant.abs() < f64::MIN_POSITIVE {
            return Self::IDENTITY;
        }
        let [[a, b, c, x], [d, e, f, y], [g, h, i, z]] = self.0;
        let rows = [
            [e * i - f * h, c * h - b * i, b * f - c * e],
            [f * g - d * i, a * i - c * g, c * d - a * f],
            [d * h - e * g, b * g - a * h, a * e - b * d],
        ];
        Self(rows.map(|row| {
            let [a, b, c] = row.map(|v| v / determinant);
            [a, b, c, -(a * x + b * y + c * z)]
        }))
    }

    /// 16 numbers in column-major order, as in FBX files.
    #[must_use]
    pub const fn columns(&self) -> [f64; 16] {
        let [[a, b, c, x], [d, e, f, y], [g, h, i, z]] = self.0;
        [a, d, g, 0.0, b, e, h, 0.0, c, f, i, 0.0, x, y, z, 1.0]
    }

    /// Relative to the parent bone.
    #[must_use]
    pub fn to_transform(&self) -> Transform {
        let (position, rotation, scale) = self.decompose();
        Transform {
            position: position.map(narrow),
            rotation: rotation.map(narrow),
            scale: scale.map(narrow),
        }
    }
}

impl From<&Transform> for Mat4 {
    fn from(transform: &Transform) -> Self {
        let Self([[a, b, c, _], [d, e, f, _], [g, h, i, _]]) =
            Self::from_quat(transform.rotation.map(f64::from));
        let [x, y, z] = transform.position.map(f64::from);
        let [sx, sy, sz] = transform.scale.map(f64::from);
        Self([
            [a * sx, b * sy, c * sz, x],
            [d * sx, e * sy, f * sz, y],
            [g * sx, h * sy, i * sz, z],
        ])
    }
}

impl Mul for Mat4 {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        let [b0, b1, b2] = other.0;
        Self(self.0.map(|[a0, a1, a2, x]| {
            let [r0, r1, r2, r3] = b0.map(|v| a0 * v);
            let [s0, s1, s2, s3] = b1.map(|v| a1 * v);
            let [t0, t1, t2, t3] = b2.map(|v| a2 * v);
            [r0 + s0 + t0, r1 + s1 + t1, r2 + s2 + t2, r3 + s3 + t3 + x]
        }))
    }
}

fn unit(q: [f64; 4]) -> [f64; 4] {
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    match length > f64::EPSILON {
        true => q.map(|v| v / length),
        false => [0.0, 0.0, 0.0, 1.0],
    }
}

/// `x, y, z, w` of a row-major rotation.
fn quat_of([[a, b, c], [d, e, f], [g, h, i]]: [[f64; 3]; 3]) -> [f64; 4] {
    // The largest part comes from the diagonal, because the others are divided by it.
    unit(if a + e + i > 0.0 {
        [h - f, c - g, d - b, 1.0 + a + e + i]
    } else if a > e && a > i {
        [1.0 + a - e - i, b + d, c + g, h - f]
    } else if e > i {
        [b + d, 1.0 + e - a - i, f + h, c - g]
    } else {
        [c + g, f + h, 1.0 + i - a - e, d - b]
    })
}

/// Angles in degrees, for the order X, Y, Z. (`Rz * Ry * Rx`)
#[must_use]
pub fn euler_xyz(rotation: Quat) -> [f64; 3] {
    let [x, y, z, w] = unit(rotation.map(f64::from));
    let roll = (2.0 * (y * z + w * x)).atan2(1.0 - 2.0 * (x * x + y * y));
    // The sine can be a bit larger than 1 because of rounding.
    let pitch = (2.0 * (w * y - x * z)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (x * y + w * z)).atan2(1.0 - 2.0 * (y * y + z * z));
    [roll, pitch, yaw].map(f64::to_degrees)
}

/// The angles of the same rotation that are the nearest to `previous`.
///
/// 3D programs blend each angle on its own. From 179° to -179°, a bone would turn almost once around.
#[must_use]
pub fn euler_near([x, y, z]: [f64; 3], previous: [f64; 3]) -> [f64; 3] {
    let near = |angles: [f64; 3]| {
        let mut distance = 0.0;
        let mut result = angles;
        for (angle, previous) in result.iter_mut().zip(previous) {
            *angle += ((previous - *angle) / 360.0).round() * 360.0;
            distance += (previous - *angle).abs();
        }
        (distance, result)
    };
    let (distance, angles) = near([x, y, z]);
    let (flipped_distance, flipped) = near([x + 180.0, 180.0 - y, z + 180.0]);
    match flipped_distance < distance {
        true => flipped,
        false => angles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_near(a: Mat4, b: Mat4) {
        let (a, b) = (a.columns(), b.columns());
        let is_near = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0e-6);
        assert!(is_near, "{a:?} != {b:?}");
    }

    #[test]
    fn decompose_and_inverse() {
        // One rotation for each branch of `quat_of`
        for euler in [
            [30.0, -45.0, 60.0],
            [180.0, 5.0, 0.0],
            [0.0, 180.0, 5.0],
            [5.0, 0.0, 180.0],
        ] {
            for scale in [[2.0, 3.0, 0.5], [-1.0, 1.0, 1.0]] {
                let matrix = Mat4::translation([1.0, 2.0, 3.0])
                    * Mat4::from_euler(euler, 0)
                    * Mat4::scale(scale);
                let (t, q, s) = matrix.decompose();
                assert_near(
                    Mat4::translation(t) * Mat4::from_quat(q) * Mat4::scale(s),
                    matrix,
                );
                assert_near(Mat4::from(&matrix.to_transform()), matrix);
                assert_near(matrix * matrix.inverse(), Mat4::IDENTITY);
            }
        }
        assert_eq!(Mat4::scale([0.0; 3]).inverse(), Mat4::IDENTITY);
    }

    #[test]
    fn euler_angles() {
        let angles = [30.0, -45.0, 120.0];
        let (_, q, _) = Mat4::from_euler(angles, 0).decompose();
        let back = euler_xyz(q.map(narrow));
        assert!(angles.iter().zip(back).all(|(a, b)| (a - b).abs() < 1.0e-4));

        assert_eq!(
            euler_near([-179.0, 0.0, 0.0], [179.0, 0.0, 0.0]),
            [181.0, 0.0, 0.0]
        );
        assert_eq!(
            euler_near([180.0, 0.0, 180.0], [0.0, 179.0, 0.0]),
            [0.0, 180.0, 0.0]
        );
    }
}
