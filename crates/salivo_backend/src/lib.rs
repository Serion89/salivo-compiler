#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
    clippy::too_many_arguments,
    clippy::module_inception,
    clippy::enum_variant_names,
    clippy::needless_range_loop,
    clippy::collapsible_match,
    clippy::cloned_ref_to_slice_refs,
    clippy::manual_strip
)]

pub mod blocks;
pub mod constants;
pub mod context;
pub mod control_flow;
pub mod diagnostics;
pub mod executable;
pub mod functions;
pub mod globals;
pub mod instructions;
pub mod jit;
pub mod linker;
pub mod object_writer;
pub mod runtime;
pub mod target;
pub mod types;
pub mod values;
pub mod verification;
