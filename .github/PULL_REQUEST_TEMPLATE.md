# Pull Request Checklist

Thank you for contributing to **Salivo**! Please complete the checklist below before submitting your Pull Request.

---

## Type of Change
- [ ] Bug fix (non-breaking change fixing an issue)
- [ ] New feature (non-breaking change adding functionality)
- [ ] Standard library addition
- [ ] Tooling / LSP / Formatter update
- [ ] Documentation update
- [ ] RFC Implementation (Link: #____)

---

## Verification Checklist

- [ ] I have read the [CONTRIBUTING.md](https://github.com/Serion89/salivo-compiler/blob/main/CONTRIBUTING.md) guide.
- [ ] My code builds cleanly without warnings (`cargo build --release --bin sf`).
- [ ] I have added tests covering my changes.
- [ ] All unit and end-to-end integration tests pass (`cargo test --workspace`).
- [ ] Formatting and linter checks pass cleanly (`cargo fmt --check`, `cargo clippy`).
- [ ] Documentation has been updated where appropriate (`salivodoc`).

---

## Summary of Changes
Provide a brief summary of what this PR does and why:

```text
- Changed X to resolve Y
- Added unit test Z
```

---

## Related Issues / RFCs
Closes #____
