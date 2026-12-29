use crate::{ReadError, fields::Fields};
use havok_document::{Document, Value};
use rig::{Bone, Skeleton};

/// The skeleton with the most bones. The others in the file are for ragdolls.
///
/// # Errors
/// The document has no valid `hkaSkeleton`.
pub fn read_skeleton(document: &Document<'_>) -> Result<Skeleton, ReadError> {
    let mut largest: Option<Skeleton> = None;
    for (_, object) in document.objects() {
        if object.class.name == "hkaSkeleton" {
            let skeleton = read(Fields(object))?;
            if largest
                .as_ref()
                .is_none_or(|other| skeleton.bones.len() > other.bones.len())
            {
                largest = Some(skeleton);
            }
        }
    }
    match largest {
        Some(skeleton) if !skeleton.bones.is_empty() => Ok(skeleton),
        _ => Err(ReadError::NoSkeleton),
    }
}

fn read(object: Fields<'_, '_>) -> Result<Skeleton, ReadError> {
    let parents = object.indices("parentIndices")?;
    let names = object.structs("bones")?;
    let poses = object.transforms("referencePose")?;
    if names.len() != parents.len() {
        return Err(object.error("parentIndices"));
    }
    if poses.len() != parents.len() {
        return Err(object.error("referencePose"));
    }

    let mut bones = Vec::with_capacity(parents.len());
    for ((fields, rest), parent) in names.zip(poses).zip(parents) {
        let [Value::String(Some(name)), ..] = fields else {
            return Err(object.error("bones"));
        };
        let name = name.clone().into_owned();
        if parent.is_some_and(|parent| parent >= bones.len()) {
            return Err(ReadError::BoneBeforeParent { bone: name });
        }
        bones.push(Bone { name, parent, rest });
    }
    Ok(Skeleton { bones })
}
