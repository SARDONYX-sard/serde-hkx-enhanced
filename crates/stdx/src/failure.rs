//! Why an input could not be read, and where.
use crate::place::Place;

/// An error on its way out. Each level adds its step to `place`.
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub position: usize,
    pub place: Option<Place>,
}

impl Failure {
    #[must_use]
    pub fn in_field(mut self, name: &'static str) -> Self {
        self.place.get_or_insert_default().enter_field(name);
        self
    }

    #[must_use]
    pub fn in_index(mut self, index: usize) -> Self {
        self.place.get_or_insert_default().enter_index(index);
        self
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// An error at `position`.
///
/// # Errors
/// Always.
pub fn error_at<T>(position: usize, message: impl Into<String>) -> Result<T> {
    Err(Failure {
        message: message.into(),
        position,
        place: None,
    })
}
