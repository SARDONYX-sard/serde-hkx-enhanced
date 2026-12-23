//! Bones, and how they move.
use crate::math::Transform;
use core::{fmt, slice::ChunksExact};
use stdx::num;

#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub bones: Vec<Bone>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Index of a bone before this one. `None` for a root.
    pub parent: Option<usize>,
    /// Relative to the parent, without an animation.
    pub rest: Transform,
}

/// All bones of one skeleton at regular intervals.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    /// Seconds from the first to the last frame.
    pub duration: f32,
    /// Sorted by time.
    pub annotations: Vec<Annotation>,
    /// The game adds the movement to other animations. The keys are poses nevertheless.
    pub is_additive: bool,
    /// All frames of the first bone, then all of the second one, ...
    ///
    /// All file formats work on one bone after the other.
    keys: Vec<Transform>,
    /// Never 0. `keys.len()` is a multiple of it.
    frame_count: usize,
}

/// An event for the game, such as the moment of a hit.
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub time: f32,
    pub text: String,
    /// Index of the bone. The game does not use it.
    pub track: u32,
}

/// There are no frames, or not all bones have the same number of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidAnimation {
    pub keys: usize,
    pub frames: usize,
}

impl fmt::Display for InvalidAnimation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { keys, frames } = self;
        write!(
            f,
            "{keys} transforms are not an animation of {frames} frames"
        )
    }
}

impl std::error::Error for InvalidAnimation {}

impl Animation {
    /// `keys`: all frames of the first bone, then all of the second one, ...
    ///
    /// # Errors
    /// There are no frames, or not all bones have the same number of them.
    pub fn new(
        duration: f32,
        frame_count: usize,
        keys: Vec<Transform>,
        mut annotations: Vec<Annotation>,
    ) -> Result<Self, InvalidAnimation> {
        if keys.is_empty() || !keys.len().is_multiple_of(frame_count) {
            return Err(InvalidAnimation {
                keys: keys.len(),
                frames: frame_count,
            });
        }
        annotations.sort_by(|a, b| a.time.total_cmp(&b.time));
        Ok(Self {
            duration,
            annotations,
            is_additive: false,
            keys,
            frame_count,
        })
    }

    /// Never 0.
    #[must_use]
    pub const fn frame_count(&self) -> usize {
        self.frame_count
    }

    /// The frames of each bone.
    pub fn tracks(&self) -> ChunksExact<'_, Transform> {
        self.keys.chunks_exact(self.frame_count)
    }

    /// Transforms of all bones at one frame.
    pub fn frame(&self, frame: usize) -> impl Iterator<Item = &Transform> {
        self.keys.iter().skip(frame).step_by(self.frame_count)
    }

    /// Frames for each second. 30 if there is only one frame.
    ///
    /// The noise of the duration is removed. e.g. 29.99998 -> 30
    #[must_use]
    pub fn frame_rate(&self) -> f64 {
        let duration = f64::from(self.duration);
        let rate = num::to_f64(self.frame_count.saturating_sub(1)) / duration;
        if !rate.is_finite() || rate <= 0.0 {
            return 30.0;
        }
        match (rate - rate.round()).abs() < 1.0e-3 {
            true => rate.round(),
            false => rate,
        }
    }
}

/// Number of frames to cover `duration` at a frame rate. `None` if this is no useful number.
///
/// Less than a 20th of a frame is noise. e.g. 1.500001 seconds at 30 are 46 frames, and not 47.
#[must_use]
pub fn frame_count(duration: f64, frame_rate: f64) -> Option<usize> {
    /// More than a day at 60. Prevents that a broken file takes all memory.
    const MAX: f64 = 6_000_000.0;
    let last = (duration * frame_rate - 0.05).ceil().max(0.0);
    let is_valid = duration >= 0.0 && frame_rate > 0.0 && last < MAX;
    is_valid.then(|| num::round_to_usize(last).saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Transform {
        Transform {
            position: [x, 0.0, 0.0],
            ..Transform::IDENTITY
        }
    }

    #[test]
    fn bones_and_frames() {
        let keys = [0.0, 1.0, 2.0, 10.0, 11.0, 12.0].map(at).to_vec();
        let animation = Animation::new(2.0 / 30.0, 3, keys.clone(), Vec::new()).unwrap();
        assert_eq!(animation.tracks().len(), 2);
        assert_eq!(animation.tracks().nth(1).unwrap(), &keys[3..]);
        assert!(animation.frame(1).eq([&at(1.0), &at(11.0)]));
        assert_eq!(animation.frame_rate(), 30.0);

        for frames in [0, 4] {
            assert!(Animation::new(1.0, frames, keys.clone(), Vec::new()).is_err());
        }
        assert!(Animation::new(1.0, 1, Vec::new(), Vec::new()).is_err());
    }

    #[test]
    fn number_of_frames() {
        assert_eq!(frame_count(1.500_001, 30.0), Some(46));
        assert_eq!(frame_count(1.51, 30.0), Some(47));
        assert_eq!(frame_count(0.0, 30.0), Some(1));
        for (duration, rate) in [(-1.0, 30.0), (1.0, 0.0), (f64::NAN, 30.0), (1.0e30, 30.0)] {
            assert_eq!(frame_count(duration, rate), None);
        }
    }
}
