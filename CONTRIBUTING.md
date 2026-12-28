# Contributing to RecompHub

Thank you for your interest in improving **RecompHub**!

## Workflow
1. **Fork** the repository and create a descriptive branch:
   ```bash
   git checkout -b feat/my-improvement
   ```
2. Keep changes focused and follow repository conventions:
   - **Rust backend (`src-tauri/src/`)**: clear code, no hardcoded personal paths, and avoid blocking I/O on async command threads.
   - **React/TypeScript frontend (`src/`)**: keep `strict: true` clean and avoid idle `backdrop-filter: blur` or continuous animation loops so idle GPU usage stays near 0%.
3. Verify the build and tests pass before submitting:
   ```powershell
   npm run build
   cargo test --manifest-path src-tauri/Cargo.toml --lib
   ```
4. Open a **Pull Request** describing what problem your change solves or what feature it adds.

## Reporting Bugs or Suggestions
Open an Issue including:
- Your RecompHub and Windows versions.
- What happened and what you expected.
- If it is a port-detection issue, include the folder layout (without copyrighted files or sensitive paths).
