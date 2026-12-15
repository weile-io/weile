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
