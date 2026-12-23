// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! What is missing in `std`, and needed by more than one crate.

pub mod num;
mod reader;

pub use reader::{Reader, TooShort};
