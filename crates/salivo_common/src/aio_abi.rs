// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 36.1 async runtime ABI, read from the canonical definition file
//! `crates/salivo_backend/src/salivo_aio_abi.def`. The semantic analyzer and the backend both use
//! this reader, so neither keeps its own copy of the intrinsic table.

use std::sync::OnceLock;

pub const ABI_DEF: &str = include_str!("../../salivo_backend/src/salivo_aio_abi.def");
/// Stage 36.4 database pooling ABI (`rtdb*`), same format.
pub const DB_ABI_DEF: &str = include_str!("../../salivo_backend/src/salivo_db_abi.def");
/// Stage 37.2 browser DOM + JavaScript FFI ABI (`rtbr*`, wasm32 only), same format.
pub const BROWSER_ABI_DEF: &str = include_str!("../../salivo_backend/src/salivo_browser_abi.def");
/// Stage 38 system telemetry ABI (`rtsys*`, Windows), same format.
pub const SYS_ABI_DEF: &str = include_str!("../../salivo_backend/src/salivo_sys_abi.def");

#[derive(Debug, Clone)]
pub struct AioFn {
    /// Name Salivo code calls (`rtaiospawn`).
    pub intrinsic: &'static str,
    /// C symbol in the runtime (`salivo_aio_spawn`).
    pub symbol: &'static str,
    /// `int` or `string`.
    pub ret: &'static str,
    /// Each `int` or `string`.
    pub params: Vec<&'static str>,
}

pub fn functions() -> &'static [AioFn] {
    static TABLE: OnceLock<Vec<AioFn>> = OnceLock::new();
    TABLE.get_or_init(|| {
        ABI_DEF
            .lines()
            .chain(DB_ABI_DEF.lines())
            .chain(BROWSER_ABI_DEF.lines())
            .chain(SYS_ABI_DEF.lines())
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('@'))
            .map(|l| {
                let cols: Vec<&'static str> = l.split('|').collect();
                AioFn {
                    intrinsic: cols[0],
                    symbol: cols[1],
                    ret: cols[2],
                    params: cols[3].split(',').filter(|p| !p.is_empty()).collect(),
                }
            })
            .collect()
    })
}

/// C symbol for an async-runtime intrinsic, if `name` is one.
pub fn symbol_for(name: &str) -> Option<&'static str> {
    if !name.starts_with("rtaio")
        && !name.starts_with("rtdb")
        && !name.starts_with("rtbr")
        && !name.starts_with("rtsys")
    {
        return None;
    }
    functions()
        .iter()
        .find(|f| f.intrinsic == name)
        .map(|f| f.symbol)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_well_formed() {
        let fns = functions();
        assert!(fns.len() > 40);
        for f in fns {
            let aio = f.intrinsic.starts_with("rtaio");
            let prefix = if aio {
                "salivo_aio_"
            } else if f.intrinsic.starts_with("rtdbmg") {
                "salivo_mongo_"
            } else if f.intrinsic.starts_with("rtdb") {
                "salivo_db_"
            } else if f.intrinsic.starts_with("rtsys") {
                "salivo_sys_"
            } else {
                assert!(f.intrinsic.starts_with("rtbr"), "{}", f.intrinsic);
                "salivo_br_"
            };
            assert!(f.symbol.starts_with(prefix), "{}", f.symbol);
            assert!(f.ret == "int" || f.ret == "string");
            assert!(f.params.iter().all(|p| *p == "int" || *p == "string"));
            // String returns must be recognised as pointers by the backend's generic call path
            // (std.db is Stage 3 only, which reads the return column instead).
            if aio {
                assert_eq!(
                    f.ret == "string",
                    f.symbol.ends_with("_str"),
                    "{}",
                    f.symbol
                );
            }
        }
        assert_eq!(symbol_for("rtaiospawn"), Some("salivo_aio_spawn"));
        assert_eq!(symbol_for("rtdbstream"), Some("salivo_db_stream"));
        assert_eq!(symbol_for("rtdbquery"), Some("salivo_db_query"));
        assert_eq!(symbol_for("rtbrquery"), Some("salivo_br_query"));
        assert_eq!(symbol_for("rtsysprocsnap"), Some("salivo_sys_proc_snap"));
        assert_eq!(symbol_for("rtsleepms"), None);
    }
}
