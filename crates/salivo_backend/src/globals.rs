// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Global variable and string literal emission.
///
/// This module provides a centralized registry for global constants,
/// ensuring that identical string literals and other globals are deduplicated
/// at the module level.
use inkwell::builder::Builder;
use inkwell::values::PointerValue;
use std::collections::HashMap;

/// Registry for module-level global variables and string constants.
pub struct GlobalRegistry<'ctx> {
    /// Cache of string literals to avoid duplicate allocations in the module.
    string_cache: HashMap<String, PointerValue<'ctx>>,
}

impl<'ctx> Default for GlobalRegistry<'ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'ctx> GlobalRegistry<'ctx> {
    pub fn new() -> Self {
        Self {
            string_cache: HashMap::new(),
        }
    }

    /// Retrieves or creates a global string pointer for the given literal.
    ///
    /// If the string has already been emitted in this module, returns the cached pointer.
    /// Otherwise, uses the builder to emit a new global string and caches it.
    ///
    /// The string is emitted as an `i8*` pointing to a null-terminated array.
    pub fn get_or_create_string(&mut self, builder: &Builder<'ctx>, s: &str) -> PointerValue<'ctx> {
        if let Some(cached) = self.string_cache.get(s) {
            return *cached;
        }

        let global_str = builder
            .build_global_string_ptr(s, ".str_lit")
            .expect("Failed to build global string pointer");
        let ptr = global_str.as_pointer_value();

        self.string_cache.insert(s.to_string(), ptr);
        ptr
    }

    /// Clears the global registry (useful for testing, but typically persists for the module lifetime).
    pub fn clear(&mut self) {
        self.string_cache.clear();
    }
}
