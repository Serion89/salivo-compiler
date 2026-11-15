#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
    clippy::manual_strip,
    clippy::collapsible_match,
    clippy::cloned_ref_to_slice_refs,
    clippy::should_implement_trait,
    clippy::needless_range_loop,
    clippy::module_inception,
    clippy::too_many_arguments,
    clippy::enum_variant_names
)]

pub mod analyzer;
pub mod pattern_analysis;
pub mod symbol_table;
pub mod types;
