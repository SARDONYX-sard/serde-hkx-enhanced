//! `ConvertKF`, `ExportKF` and `Retarget`
use crate::{Command, Paths, options::Options, output, target};
use hkxc_common::{
    animation::{self, Format, read_skeleton, second_path, skeletons_near},
    contents,
    error::{Error, Result},
    files,
};
use rig::{Animation, Skeleton};
use std::{collections::HashMap, path::Path};

pub fn run(
    command: Command,
    options: &Options,
    paths: &Paths,
    input: &Path,
    inner: &Path,
) -> Result<()> {
    let near = || match skeletons_near(input).as_slice() {
        [skeleton] => read_skeleton(skeleton),
        [] => Err(Error::other(
            "there is no skeleton in `character assets` near the file",
        )),
        _ => Err(Error::other(
            "there is more than one skeleton near the file",
        )),
    };
    let skeleton = match &paths.skeleton {
        Some(path) => read_skeleton(path)?,
        None => near()?,
    };
    let output = |extension| match (&paths.output, command) {
        (None, Command::ConvertKf | Command::ExportKf) => input.with_extension(extension),
        _ => output(paths, input, inner, extension),
    };
    let read_hkx = |skeleton: &Skeleton| {
        files::with_document(input, |document| {
            rig_hkx::read_animations(&document, skeleton).map_err(Error::other)
        })
    };

    let animations = match command {
        Command::ExportKf => {
            let mut output = output("kf");
            for animation in read_hkx(&skeleton)? {
                animation::write(&output, &animation, &skeleton, &[], Format::Kf)?;
                output = second_path(&output);
            }
            return Ok(());
        }
        Command::ConvertKf => {
            let mut animation = animation::read(input, &skeleton, 30.0)?;
            animation.is_additive |= options.is_additive;
            vec![animation]
        }
        _ => {
            let old = near()?;
            let animations = read_hkx(&old)?.into_iter();
            animations
                .map(|animation| retarget(&animation, &old, &skeleton))
                .collect::<Result<_>>()?
        }
    };
    let (target, extension) = target(options, paths.output.as_deref());
    let mut output = output(extension);
    for animation in animations {
        let document = animation::to_document(&animation, &skeleton)?;
        files::write(&output, contents::write(document, target)?)?;
        output = second_path(&output);
    }
    Ok(())
}

/// Bones with the same name move in the same way, and all others rest.
fn retarget(animation: &Animation, from: &Skeleton, to: &Skeleton) -> Result<Animation> {
    let frames = animation.frame_count();
    let tracks: HashMap<_, _> = from
        .bones
        .iter()
        .map(|bone| bone.name.to_lowercase())
        .zip(animation.tracks())
        .collect();
    let mut keys = Vec::with_capacity(to.bones.len().saturating_mul(frames));
    let mut has_any = false;
    for bone in &to.bones {
        match tracks.get(&bone.name.to_lowercase()) {
            Some(track) => {
                keys.extend_from_slice(track);
                has_any = true;
            }
            None => keys.extend(std::iter::repeat_n(bone.rest, frames)),
        }
    }
    if !has_any {
        return Err(Error::other(
            "the skeletons have no bone with the same name",
        ));
    }
    let annotations = animation.annotations.clone();
    let mut new =
        Animation::new(animation.duration, frames, keys, annotations).map_err(Error::other)?;
    new.is_additive = animation.is_additive;
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig::{Bone, Transform};

    #[test]
    fn bones_with_the_same_name() {
        let at = |x| Transform {
            position: [x, 0.0, 0.0],
            ..Transform::IDENTITY
        };
        let skeleton = |names: &[&str], x| Skeleton {
            bones: names
                .iter()
                .map(|name| Bone {
                    name: (*name).to_owned(),
                    parent: None,
                    rest: at(x),
                })
                .collect(),
        };
        let from = skeleton(&["A", "B"], 0.0);
        let keys = [1.0, 2.0, 3.0, 4.0].map(at).to_vec();
        let animation = Animation::new(1.0, 2, keys, Vec::new()).unwrap();

        let new = retarget(&animation, &from, &skeleton(&["b", "C"], 9.0)).unwrap();
        assert!(new.tracks().flatten().eq(&[3.0, 4.0, 9.0, 9.0].map(at)));
        assert!(retarget(&animation, &from, &skeleton(&["C"], 9.0)).is_err());
    }
}
