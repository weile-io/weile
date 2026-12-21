# Security Policy

Thanks for helping keep Weile safe.

If you believe you have found a security vulnerability, **please do not open a public GitHub
issue.** Report it privately instead.

## Supported versions

Weile has no stable releases yet. Security fixes are made on the `main` branch and go into the
next CI build. Older builds are not supported.

## Reporting a vulnerability

Please use GitHub's private vulnerability reporting for this repository: *Security* tab →
*Report a vulnerability*.

Include as much of the following as you can:

- a short description of the issue
- steps to reproduce or a proof of concept
- the affected commit or CI build, and your operating system
- the impact you see
- any suggested mitigation

Please do not include real notes or contact data in the report; use made-up data.

## Areas of particular interest

Weile is a local desktop app, but some parts accept input from outside the app's own UI:

- the **MCP server for AI agents** on `127.0.0.1` (token, host and origin checks; see
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), 6.9)
- the **attachment protocol** `weile-file://` and the handling of dropped or pasted files (6.11)
- **imports** of vCard files and opening an existing library (6.10, 6.11)
- the **sync between devices** (6.21b, code in `crates/weile-sync`; not yet usable from the app,
  stage 3b): TLS 1.3 only, both sides present a self-signed Ed25519 key and a device is recognised
  by the SHA-256 fingerprint of that key. Pairing needs a six-digit code that both people compare;
  one side commits to its random value before seeing the other's, so a man in the middle gets a
  single attempt (1 in 10^6). Outside pairing, any key that is not paired is rejected before a
  single sync message is read. Removing a device is global and final per key: a removed key can
  only come back as a new key ("re-pair"). Removal records are not signed, so any paired device
  (including a stolen one that has not been removed yet) can remove any other device for good;
  that is accepted. Frames before authentication are limited to 64 KiB. Nothing listens on
  the network unless sync is started. Package contents from a paired device are checked (size
  limits, clock more than a day ahead, duplicate block IDs), but a paired device is trusted with
  the library's content by design. Reports about the pairing, the handshake or the package
  checks are very welcome.

Notes, contact details and the MCP token are stored unencrypted in the database by design
(6.9, 6.11); Weile relies on disk encryption. Reports that only restate this are out of scope.

## What to expect

Weile is maintained by one person, so responses are best effort. We will try to:

- acknowledge your report within a few business days
- reproduce and assess it
- work on a fix or mitigation if the issue is valid
- coordinate public disclosure once a fixed build is available

Please give us a reasonable amount of time to investigate and ship a fix before publishing
details. We appreciate responsible disclosure and good-faith research.

## Out of scope

Unless they show a real security impact:

- missing hardening with no practical exploit
- attacks that require an attacker who can already read or write the user's files or run code
  as the user
- issues that only affect unsupported old builds
- purely theoretical issues with no plausible attack path

If you are unsure whether something qualifies, please still report it privately.
