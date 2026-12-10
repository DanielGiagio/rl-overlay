---
name: release-check
description: >-
  Runs formatting, linting, unit tests, and a release build of rl-app to verify
  the workspace is ready for release. Use this skill when the user asks for a
  release check, pre-release verification, or full CI-style validation.
---

# Release Check

Verify formatting, lints, tests, and the release binary for `rl-overlay`.

## Steps

Run each command in order from the workspace root and confirm every step exits with code `0`:

1. **Formatting check**
   ```powershell
   cargo fmt --all -- --check
   ```
   If formatting fails, report the diff (or run `cargo fmt --all` if asked to fix) and re-verify.

2. **Clippy lint check (all targets, warnings as errors)**
   ```powershell
   cargo clippy --workspace --all-targets -- -D warnings
   ```

3. **Workspace test suite**
   ```powershell
   cargo test --workspace
   ```

4. **Release build (`rl-app`)**
   ```powershell
   cargo build --release -p rl-app
   ```

## Validation

- Confirm all four commands exited with status `0` and zero warnings.
- Verify `target/release/rl-app.exe` exists after the release build completes.
- Summarize the pass/fail result of each step concisely; if any step fails, include the relevant compiler, clippy, or test diagnostic.
