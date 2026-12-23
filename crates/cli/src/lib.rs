//! What `hkxc` and `hkxcmd` have in common.
#[cfg(feature = "animation")]
pub mod animation;
pub mod contents;
pub mod error;
pub mod files;
pub mod progress;

#[cfg(test)]
mod test_dir;
