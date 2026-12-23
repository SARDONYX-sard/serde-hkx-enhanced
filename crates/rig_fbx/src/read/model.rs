//! Where a bone is, relative to its parent
use super::{node::Node, vec3};
use rig::{Mat4, Transform, quat_from_euler_xyz};
use stdx::num;

/// How the curves of a bone become its transform:
///
/// ```text
/// T * RotationOffset * RotationPivot * PreRotation * R * PostRotation⁻¹ * RotationPivot⁻¹
///   * ScalingOffset * ScalingPivot * S * ScalingPivot⁻¹
/// ```
///
/// Blender only uses `T * R * S`, but Maya and 3ds Max also use the others.
pub struct Model {
    /// Values without a curve
    parts: [[f64; 3]; 3],
    /// Order of the axes. See [`Mat4::from_euler`]
    order: i64,
    /// What is between `T` and `R`, between `R` and `S`, and after `S`. `None` if there is nothing.
    others: Option<[Mat4; 3]>,
}

impl Model {
    /// `nodes`: the model, and default values
    pub fn new(nodes: [Option<&Node<'_>>; 2]) -> Self {
        let values = |name| {
            let mut nodes = nodes.into_iter().flatten();
            nodes.find_map(|node| node.property(name))
        };
        let vector = |name| values(name).and_then(vec3);
        let of = |name| vector(name).unwrap_or_default();
        let translation = |name| Mat4::translation(of(name));
        let rotation = |name| Mat4::from_euler(of(name), 0);

        let pivot = translation("RotationPivot");
        let scaling_pivot = translation("ScalingPivot");
        let others = [
            translation("RotationOffset") * pivot * rotation("PreRotation"),
            rotation("PostRotation").inverse()
                * pivot.inverse()
                * translation("ScalingOffset")
                * scaling_pivot,
            scaling_pivot.inverse(),
        ];
        Self {
            parts: [
                of("Lcl Translation"),
                of("Lcl Rotation"),
                vector("Lcl Scaling").unwrap_or([1.0; 3]),
            ],
            order: values("RotationOrder")
                .and_then(|values| values.first()?.int())
                .unwrap_or(0),
            others: (others != [Mat4::IDENTITY; 3]).then_some(others),
        }
    }

    fn transform(&self, [t, r, s]: [[f64; 3]; 3]) -> Transform {
        match &self.others {
            None if self.order == 0 => Transform {
                position: t.map(num::narrow),
                rotation: quat_from_euler_xyz(r.map(|angle| num::narrow(angle.to_radians()))),
                scale: s.map(num::narrow),
            },
            others => {
                let [before, between, after] = others.unwrap_or_default();
                let rotation = Mat4::from_euler(r, self.order);
                let matrix = Mat4::translation(t) * before * rotation * between;
                (matrix * Mat4::scale(s) * after).to_transform()
            }
        }
    }
}

/// Of each axis of the position, the rotation and the scale
#[derive(Default)]
pub struct Curves([[Curve; 3]; 3]);

#[derive(Default)]
pub struct Curve {
    /// Sorted
    pub times: Vec<f64>,
    pub values: Vec<f64>,
    /// Without keys
    pub default: Option<f64>,
}

impl Curves {
    pub fn part(&mut self, property: &str) -> Option<&mut [Curve; 3]> {
        let Self([translation, rotation, scaling]) = self;
        match property {
            "Lcl Translation" => Some(translation),
            "Lcl Rotation" => Some(rotation),
            "Lcl Scaling" => Some(scaling),
            _ => None,
        }
    }

    /// Times of the first and the last key
    pub fn range(&self) -> Option<(f64, f64)> {
        let curves = self.0.iter().flatten();
        curves
            .filter_map(|curve| Some((*curve.times.first()?, *curve.times.last()?)))
            .reduce(|(a, b), (start, stop)| (a.min(start), b.max(stop)))
    }

    /// `times`: sorted
    pub fn sample(&self, model: &Model, times: &[f64], out: &mut Vec<Transform>) {
        let mut parts = model.parts;
        for (value, curve) in parts.iter_mut().flatten().zip(self.0.iter().flatten()) {
            *value = curve.default.unwrap_or(*value);
        }
        let mut next = [[0; 3]; 3];
        out.extend(times.iter().map(|time| {
            let curves = self.0.iter().flatten().zip(next.iter_mut().flatten());
            for (value, (curve, next)) in parts.iter_mut().flatten().zip(curves) {
                if let Some(key) = curve.at(*time, next) {
                    *value = key;
                }
            }
            model.transform(parts)
        }));
    }
}

impl Curve {
    /// `next`: first key after the last `time`. Times must not go back.
    fn at(&self, time: f64, next: &mut usize) -> Option<f64> {
        while self.times.get(*next).is_some_and(|key| *key <= time) {
            *next = next.saturating_add(1);
        }
        let key = |index: usize| Some((*self.times.get(index)?, *self.values.get(index)?));
        let before = next.checked_sub(1).and_then(key);
        match (before, key(*next)) {
            (Some((start, a)), Some((stop, b))) => {
                Some(a + (b - a) * (time - start) / (stop - start))
            }
            (Some((_, value)), None) | (None, Some((_, value))) => Some(value),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_keys() {
        let curve = Curve {
            times: vec![1.0, 2.0, 4.0],
            values: vec![10.0, 20.0, 0.0],
            default: None,
        };
        let mut next = 0;
        let values = [0.0, 1.0, 1.5, 3.0, 4.0, 9.0].map(|time| curve.at(time, &mut next).unwrap());
        assert_eq!(values, [10.0, 10.0, 15.0, 10.0, 0.0, 0.0]);
        assert_eq!(Curve::default().at(0.0, &mut 0), None);
    }
}
