//! Where in a document something is.
use core::fmt;

/// A field of an object, for messages. e.g. `#0010 hkbStateMachine.states[3].name`
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Place {
    /// e.g. `#0010`
    pub object: String,
    pub class: &'static str,
    /// From the innermost step to the outermost, as an error passes them on its way out.
    steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Field(&'static str),
    Index(usize),
}

impl Place {
    pub(crate) fn enter_field(&mut self, name: &'static str) {
        self.steps.push(Step::Field(name));
    }

    pub(crate) fn enter_index(&mut self, index: usize) {
        self.steps.push(Step::Index(index));
    }

    /// From the outermost to the innermost, for a walk from the outside.
    pub(crate) fn reversed(mut self) -> Self {
        self.steps.reverse();
        self
    }

    pub(crate) fn leave(&mut self) {
        self.steps.pop();
    }

    /// e.g. `states[3].name`
    #[must_use]
    pub fn path(&self) -> String {
        let mut path = String::new();
        for step in self.steps.iter().rev() {
            match step {
                Step::Field(name) => {
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(name);
                }
                Step::Index(index) => path.push_str(&format!("[{index}]")),
            }
        }
        path
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.object, self.class)?;
        if !self.steps.is_empty() {
            write!(f, ".{}", self.path())?;
        }
        Ok(())
    }
}
