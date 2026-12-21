# Contributing to Iris

Thank you for caring about Iris.

Iris is built and maintained independently by [Abhishek](https://github.com/imaxisXD) with a strong opinion about how it should look and feel — and with limited time to review code. Reviewing a large PR usually takes more effort than writing one, so **small, focused bug fixes are the most likely to be merged**.

## The Best Ways to Help

You don't need to open a PR to make a real difference:

- **Report clear bugs** in [GitHub Issues](https://github.com/imaxisXD/iris/issues/new/choose) with steps, your OS/Iris version, and the app where it happened.
- **Help triage existing issues:** confirm whether a bug still happens on the latest release, link duplicates, or test a fix on your setup.
- **Share ideas and workflows** in [Discussions → Ideas](https://github.com/imaxisXD/iris/discussions/categories/ideas) before writing code.

## What We're Not Accepting Unsolicited PRs For

To save your time, please do not open unsolicited PRs for:

- **New features or major UX changes** without an approved [Ideas discussion](https://github.com/imaxisXD/iris/discussions/categories/ideas) first
- **UI redesigns** that break away from Iris's risograph-zine character and plain-spoken copy
- **Cloud APIs, user accounts, telemetry, or analytics** (Iris is private and on-device by design)
- **Broad style cleanups, unsolicited refactors, or full platform rewrites**

If you want something outside Iris's scope, you are always free to fork under GNU GPLv3 using your own name and branding (see [TRADEMARK.md](TRADEMARK.md)).

## Rules for a Pull Request

Even a PR that follows these rules may be closed if it doesn't fit Iris's direction — we appreciate the effort, but we can't promise a review or merge for every submission.

### 1. Fix a bug (or link an approved idea)
A crash, regression, wrong paste/focus behavior, shortcut conflict, or real performance/memory bug is a great PR. A change to how Iris behaves is a feature even if the title says "fix" — discuss it in [Ideas](https://github.com/imaxisXD/iris/discussions/categories/ideas) first.

### 2. One problem per PR
Fix one thing cleanly, along with the tests it needs. Unrelated cleanups, refactors, or a second bug fix belong in separate PRs.

### 3. Show that it works
Explain how you reproduced the issue, how you verified the fix in the real app, and what you observed. **"Tests pass" alone is not enough** for user-facing or behavior changes.

- **UI changes:** attach clear before and after screenshots to the PR description.
- **Motion, timing, or panel-growth changes:** attach a short screen recording.
- Upload media directly in the PR description — do not commit screenshots or recordings to the repository.

### 4. Own your code (AI-assisted PRs)
Using AI coding tools is fine, **as long as you understand every line you submit and tested the built app yourself**. Mention the model/tool you used in the PR description. Unreviewed AI-generated drive-by PRs or automated spam will be closed, and repeat spam accounts will be blocked.

### 5. Keep your queue small and mergeable
- Please keep at most **3 open PRs** at a time.
- Keep your branch up to date with `main`; PRs with unresolved merge conflicts and no activity for 7 days may be closed.

## Building & Testing

See **Build it from source** and **For developers** in [README.md](README.md) for setup and test commands:

```bash
(cd gpui && cargo test)                          # interface, settings, tones, shortcuts & update rules
(cd gpui && cargo check --no-default-features)   # release build without snapshot tooling
swift test                                       # Swift rewriter & protector rules
```

## Contributor License Agreement (CLA)

Iris's source code is licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-only`) and maintained by [Abhishek](https://github.com/imaxisXD).

To keep Iris sustainable — including retaining the ability to offer commercial or team licenses, sponsor-funded builds, or app store distributions alongside the open-source GPLv3 release — every contribution is accepted under the following terms:

1. **You keep your copyright.** You retain ownership of your original work.
2. **Permission to use and relicense.** By submitting a pull request, patch, or other contribution to Iris, you grant Abhishek and his successors a perpetual, worldwide, non-exclusive, irrevocable, royalty-free copyright and patent license to use, reproduce, modify, display, perform, sublicense, distribute, and relicense your contribution under the GNU GPLv3 and/or other open-source or commercial licenses.
3. **Originality and authority.** You confirm that your contribution is your own original work (or that you have the necessary rights and employer permissions, if applicable, to submit it under these terms) and that it does not knowingly violate any third party's intellectual property rights.
4. **No brand rights granted.** Submitting a contribution does not grant rights to the Iris name, artwork, or trademarks (see [TRADEMARK.md](TRADEMARK.md)).

*(Automated CLA sign-off checks may also be enabled on pull requests.)*

## Security & Questions

- **Security or privacy bugs:** report privately via [SECURITY.md](SECURITY.md).
- **Questions, sponsorships, or licensing:** open a [Discussion](https://github.com/imaxisXD/iris/discussions) or email [sunny735084@gmail.com](mailto:sunny735084@gmail.com).
