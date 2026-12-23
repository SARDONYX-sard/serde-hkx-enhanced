// https://github.com/ShikyoKira/Project-New-Reign---Nemesis-Main/blob/208c13398663ae70a467a67bca8feec3b0df0861/Nemesis_Havok/src/Serialize/XmlSerializer.cpp#L69-L215
// SPDX-FileCopyrightText: (C) 2026
// SPDX-FileCopyrightText: (C) 2020 ShikyoKira
// SPDX-License-Identifier: GPL-3.0-or-later

//! Skyrim hkxcmd-compatible object IDs and XML order. See [`assign_ids`].
mod document;

pub use document::{IdError, assign_ids};
