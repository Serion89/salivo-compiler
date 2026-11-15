// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::diagnostics::BackendError;
use crate::target::{SalivoOptLevel, TargetConfig, TargetManager};
use inkwell::module::Module;
use inkwell::targets::TargetMachine;

extern "C" {
    fn rtconcat(a: *const i8, b: *const i8) -> *mut i8;
    fn rtintstr(val: i64) -> *mut i8;
    fn rtstrint(s: *const i8) -> i64;
    fn rtstrfloat(s: *const i8) -> f64;
    fn rtfloatstr(val: f64) -> *mut i8;
    fn rtreadline() -> *mut i8;
    fn rtreadint() -> i64;
    fn rtreadfloat() -> f64;
    fn rtupper(s: *const i8) -> *mut i8;
    fn rtlower(s: *const i8) -> *mut i8;
    fn rtstrupper(s: *const i8) -> *mut i8;
    fn rtstrlower(s: *const i8) -> *mut i8;
    fn rtstrlen(s: *const i8) -> i64;
    fn rtsubstr(s: *const i8, start: i64, len: i64) -> *mut i8;
    fn rttrim(s: *const i8) -> *mut i8;
    fn rtgetenv(key: *const i8) -> *mut i8;
    fn rtflushstdout();
    fn rtpanic(msg: *const i8);
    fn rtutf8valid(s: *const i8, len: i64) -> i32;
    fn rtutf8bound(s: *const i8, len: i64, offset: i64) -> i32;
    fn rtutf8slice(s: *const i8, start: i64, end: i64) -> *mut i8;
    fn rtutf8charat(s: *const i8, char_index: i64) -> i64;
    fn rtutf8next(s: *const i8, len: i64, inout_offset: *mut i64) -> i64;
    fn rtutf8count(s: *const i8) -> i64;
    fn rtcontains(s: *const i8, sub: *const i8) -> i32;
    fn rtstartsw(s: *const i8, prefix: *const i8) -> i32;
    fn rtendsw(s: *const i8, suffix: *const i8) -> i32;
    fn rtfind(s: *const i8, sub: *const i8) -> i64;
    fn rtrfind(s: *const i8, sub: *const i8) -> i64;
    fn rtreplace(s: *const i8, from: *const i8, to: *const i8) -> *mut i8;
    fn rtpush(s: *const i8, append_str: *const i8) -> *mut i8;
    fn rtpushchar(s: *const i8, codepoint: i64) -> *mut i8;
    fn rtreserve(s: *const i8, cap: i64) -> *mut i8;
    fn rtclear(s: *const i8) -> *mut i8;
    fn rtrepeat(s: *const i8, count: i64) -> *mut i8;
    fn rtpadstart(s: *const i8, target_len: i64, pad: *const i8) -> *mut i8;
    fn rtpadend(s: *const i8, target_len: i64, pad: *const i8) -> *mut i8;
    fn rtfmtdebug(s: *const i8) -> *mut i8;
    fn rtdebugstr(s: *const i8) -> *mut i8;
    fn rtboolstr(val: i64) -> *mut i8;
    fn rtcharstr(val: i64) -> *mut i8;
    fn rtdebugchar(val: i64) -> *mut i8;
    fn rtidentitystr(s: *const i8) -> *mut i8;
    fn rtmemcopy(src: i64, dest: i64, count: i64);
    fn rtmemmove(src: i64, dest: i64, count: i64);
    fn rtmemfill(dest: i64, val: i64, count: i64);
}

pub struct JitEngine;

impl JitEngine {
    /// Executes an in-memory LLVM IR module using LLVM JIT execution engine with default optimizations.
    pub fn run_module(module: &Module) -> Result<i32, BackendError> {
        let config = TargetConfig::default();
        let tm = TargetManager::create_target_machine(&config)?;
        Self::run_module_with_target(module, &tm, config.opt_level)
    }

    /// Executes an in-memory LLVM IR module using LLVM JIT execution engine with a specific TargetMachine and OptLevel.
    pub fn run_module_with_target(
        module: &Module,
        target_machine: &TargetMachine,
        opt_level: SalivoOptLevel,
    ) -> Result<i32, BackendError> {
        if opt_level != SalivoOptLevel::Debug {
            TargetManager::optimize_module(target_machine, module, opt_level)?;
        }

        let ee = module
            .create_jit_execution_engine(opt_level.to_llvm())
            .map_err(|e| {
                BackendError::LinkerError(format!(
                    "Failed to create LLVM JIT execution engine: {:?}",
                    e
                ))
            })?;

        if let Some(f) = module.get_function("rtconcat") {
            ee.add_global_mapping(&f, rtconcat as *const () as usize);
        }
        if let Some(f) = module.get_function("rtintstr") {
            ee.add_global_mapping(&f, rtintstr as *const () as usize);
        }
        if let Some(f) = module.get_function("rtstrint") {
            ee.add_global_mapping(&f, rtstrint as *const () as usize);
        }
        if let Some(f) = module.get_function("rtstrfloat") {
            ee.add_global_mapping(&f, rtstrfloat as *const () as usize);
        }
        if let Some(f) = module.get_function("rtfloatstr") {
            ee.add_global_mapping(&f, rtfloatstr as *const () as usize);
        }
        if let Some(f) = module.get_function("rtreadline") {
            ee.add_global_mapping(&f, rtreadline as *const () as usize);
        }
        if let Some(f) = module.get_function("rtreadint") {
            ee.add_global_mapping(&f, rtreadint as *const () as usize);
        }
        if let Some(f) = module.get_function("rtreadfloat") {
            ee.add_global_mapping(&f, rtreadfloat as *const () as usize);
        }
        if let Some(f) = module.get_function("rtupper") {
            ee.add_global_mapping(&f, rtupper as *const () as usize);
        }
        if let Some(f) = module.get_function("rtlower") {
            ee.add_global_mapping(&f, rtlower as *const () as usize);
        }
        if let Some(f) = module.get_function("rtstrupper") {
            ee.add_global_mapping(&f, rtstrupper as *const () as usize);
        }
        if let Some(f) = module.get_function("rtstrlower") {
            ee.add_global_mapping(&f, rtstrlower as *const () as usize);
        }
        if let Some(f) = module.get_function("rtstrlen") {
            ee.add_global_mapping(&f, rtstrlen as *const () as usize);
        }
        if let Some(f) = module.get_function("rtsubstr") {
            ee.add_global_mapping(&f, rtsubstr as *const () as usize);
        }
        if let Some(f) = module.get_function("rttrim") {
            ee.add_global_mapping(&f, rttrim as *const () as usize);
        }
        if let Some(f) = module.get_function("rtgetenv") {
            ee.add_global_mapping(&f, rtgetenv as *const () as usize);
        }
        if let Some(f) = module.get_function("rtflushstdout") {
            ee.add_global_mapping(&f, rtflushstdout as *const () as usize);
        }
        if let Some(f) = module.get_function("rtpanic") {
            ee.add_global_mapping(&f, rtpanic as *const () as usize);
        }
        if let Some(f) = module.get_function("rtutf8valid") {
            ee.add_global_mapping(&f, rtutf8valid as *const () as usize);
        }
        if let Some(f) = module.get_function("rtutf8bound") {
            ee.add_global_mapping(&f, rtutf8bound as *const () as usize);
        }
        if let Some(f) = module.get_function("rtutf8slice") {
            ee.add_global_mapping(&f, rtutf8slice as *const () as usize);
        }
        if let Some(f) = module.get_function("rtutf8charat") {
            ee.add_global_mapping(&f, rtutf8charat as *const () as usize);
        }
        if let Some(f) = module.get_function("rtutf8next") {
            ee.add_global_mapping(&f, rtutf8next as *const () as usize);
        }
        if let Some(f) = module.get_function("rtutf8count") {
            ee.add_global_mapping(&f, rtutf8count as *const () as usize);
        }
        if let Some(f) = module.get_function("rtcontains") {
            ee.add_global_mapping(&f, rtcontains as *const () as usize);
        }
        if let Some(f) = module.get_function("rtstartsw") {
            ee.add_global_mapping(&f, rtstartsw as *const () as usize);
        }
        if let Some(f) = module.get_function("rtendsw") {
            ee.add_global_mapping(&f, rtendsw as *const () as usize);
        }
        if let Some(f) = module.get_function("rtfind") {
            ee.add_global_mapping(&f, rtfind as *const () as usize);
        }
        if let Some(f) = module.get_function("rtrfind") {
            ee.add_global_mapping(&f, rtrfind as *const () as usize);
        }
        if let Some(f) = module.get_function("rtreplace") {
            ee.add_global_mapping(&f, rtreplace as *const () as usize);
        }
        if let Some(f) = module.get_function("rtpush") {
            ee.add_global_mapping(&f, rtpush as *const () as usize);
        }
        if let Some(f) = module.get_function("rtpushchar") {
            ee.add_global_mapping(&f, rtpushchar as *const () as usize);
        }
        if let Some(f) = module.get_function("rtreserve") {
            ee.add_global_mapping(&f, rtreserve as *const () as usize);
        }
        if let Some(f) = module.get_function("rtclear") {
            ee.add_global_mapping(&f, rtclear as *const () as usize);
        }
        if let Some(f) = module.get_function("rtrepeat") {
            ee.add_global_mapping(&f, rtrepeat as *const () as usize);
        }
        if let Some(f) = module.get_function("rtpadstart") {
            ee.add_global_mapping(&f, rtpadstart as *const () as usize);
        }
        if let Some(f) = module.get_function("rtpadend") {
            ee.add_global_mapping(&f, rtpadend as *const () as usize);
        }
        if let Some(f) = module.get_function("rtfmtdebug") {
            ee.add_global_mapping(&f, rtfmtdebug as *const () as usize);
        }
        if let Some(f) = module.get_function("rtdebugstr") {
            ee.add_global_mapping(&f, rtdebugstr as *const () as usize);
        }
        if let Some(f) = module.get_function("rtboolstr") {
            ee.add_global_mapping(&f, rtboolstr as *const () as usize);
        }
        if let Some(f) = module.get_function("rtcharstr") {
            ee.add_global_mapping(&f, rtcharstr as *const () as usize);
        }
        if let Some(f) = module.get_function("rtdebugchar") {
            ee.add_global_mapping(&f, rtdebugchar as *const () as usize);
        }
        if let Some(f) = module.get_function("rtidentitystr") {
            ee.add_global_mapping(&f, rtidentitystr as *const () as usize);
        }
        if let Some(f) = module.get_function("rtmemcopy") {
            ee.add_global_mapping(&f, rtmemcopy as *const () as usize);
        }
        if let Some(f) = module.get_function("rtmemmove") {
            ee.add_global_mapping(&f, rtmemmove as *const () as usize);
        }
        if let Some(f) = module.get_function("rtmemfill") {
            ee.add_global_mapping(&f, rtmemfill as *const () as usize);
        }

        type MainFn = unsafe extern "C" fn() -> i64;
        let main_fn = unsafe {
            ee.get_function::<MainFn>("main").map_err(|e| {
                BackendError::LinkerError(format!(
                    "Main entry symbol 'main' not found in JIT module: {:?}",
                    e
                ))
            })?
        };

        let exit_code = unsafe { main_fn.call() };
        use std::io::Write;
        let _ = std::io::stdout().flush();
        Ok(exit_code as i32)
    }
}
