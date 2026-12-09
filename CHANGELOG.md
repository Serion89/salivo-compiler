# Changelog

## Unreleased

### Breaking Changes
- **Immutable `let` enforcement (DR.1):** Plain `let` bindings are now immutable; user programs that reassign or compound-assign (`=`, `+=`, `-=`, etc.) a plain `let` variable (including rebinding a `Vec` with `v = push<T>(v, val)`) must add `mut` (`let mut x`). Struct field writes (`p.x = 1`), collection element/mutator calls, `global let`, and inner-block shadowing remain allowed.
