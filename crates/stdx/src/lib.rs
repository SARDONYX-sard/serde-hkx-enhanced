// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! What is missing in `std`, and needed by more than one crate.

pub mod dump;
pub mod failure;
pub mod num;
pub mod place;
mod reader;
pub mod xml;

pub use reader::{Reader, TooShort};
