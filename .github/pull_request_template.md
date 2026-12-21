<!--
Read CONTRIBUTING.md before opening a PR. Iris is maintained independently with limited
review capacity, so small, focused bug fixes are the most likely to be merged.
Features need an approved Ideas discussion first. Solve one problem per PR.
-->

## Problem

<!-- Explain the bug in a sentence or two and link the issue (or approved Ideas discussion). -->

## Change

<!-- Explain what this PR changes and why. Keep unrelated cleanups in their own PR. -->

## Platforms & areas

<!-- Check or note what this touches, and flag anything you could not test directly. -->

- [ ] macOS (`gpui/` / Swift helper)
- [ ] Windows (`gpui/` / `textbridge_win.rs` / `update_win.rs`)
- [ ] Shared rewrite logic (`Sources/IrisCore`)
- [ ] Docs only

## Verification

<!-- "Tests pass" alone is not enough for app or behavior changes. Describe how you
checked it in the real app and what you saw.

- For UI changes, attach before and after screenshots directly in the PR description.
- For motion, timing, or panel-growth changes, attach a short screen recording.
- Do not commit PR-only screenshots or recordings into the repository. -->

## AI disclosure

<!-- If an AI coding agent or model helped write this PR, name it here and confirm
you reviewed every line and tested the built app yourself. -->

## Checklist

- [ ] Focused on one problem
- [ ] Local tests pass (`(cd gpui && cargo test)` and/or `swift test`)
- [ ] Follows [CONTRIBUTING.md](CONTRIBUTING.md) (including the CLA)
