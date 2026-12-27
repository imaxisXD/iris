# Security Policy

Iris runs locally on your computer and never sends your text to a cloud server. Because Iris uses OS accessibility APIs, temporarily leases the clipboard to paste fixes, downloads local models, and verifies signed updates, we take security and privacy reports seriously.

## Reporting a Vulnerability

**Please do not report security or privacy vulnerabilities in a public GitHub issue or pull request.**

Instead, report them privately using either option:

1. **GitHub Private Vulnerability Reporting (preferred):** [Open a private security advisory](https://github.com/imaxisXD/iris/security/advisories/new)
2. **Email:** [sunny735084@gmail.com](mailto:sunny735084@gmail.com) with `[Security]` in the subject line

Include enough detail to reproduce the issue (Iris version, OS, steps, and impact). Please redact any personal text or secrets before sending logs or recordings. **Report a bug** in Iris opens a public GitHub page, so don't use it for this.

Iris is maintained independently, so expect a best-effort response within a few days. Please give us reasonable time to investigate and ship a fix before disclosing details publicly.

## What Is in Scope

Examples of issues we want to hear about privately:

- **Unexpected data exfiltration:** draft text, settings, dictionary words, or user identifiers leaving the device. The only intended network requests are model downloads from Hugging Face and update checks / release downloads from `github.com/imaxisXD/iris`.
- **Private text in a report:** the list of what Iris did (`record.log`, and what **Report a bug** shows) holding anything somebody wrote, Iris's answer, a file's or a person's name, or a folder. It's built so that it can't, so please tell us if you see one.
- **Password-field or excluded-app bypasses:** Iris reading or modifying text inside password/secure fields or apps listed under **Settings › Apps › Turned off in**.
- **Update verification bypasses:** bypassing Ed25519 signature or SHA-256 verification on the update feed (`policy.json`) or installers, or tricking Iris into running an untrusted update binary.
- **Clipboard or text-bridge leaks:** failing to mark temporary paste data or exposing clipboard contents beyond the paste lease.
- **Code execution or memory-safety bugs** triggered by untrusted text input, update metadata, or IPC messages.

## Out of Scope

- An attacker who already has local code execution or full OS privileges under the same user account.
- Model-quality issues (e.g., an LLM suggesting an awkward rewrite) — please file those as regular [bug reports](https://github.com/imaxisXD/iris/issues/new/choose).
- macOS's expected first-run Gatekeeper prompt for open-source builds that aren't Apple-notarized (documented in [README.md](README.md)).
