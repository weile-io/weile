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
- the **sync between devices** (6.21b and 6.21c, code in `crates/weile-sync` and
  `src-tauri/src/sync`; only in DEV and TEST builds so far), see the next section. Reports about the
  pairing, the handshake or the checks of received data are very welcome.

Notes, contact details and the MCP token are stored unencrypted in the database by design
(6.9, 6.11), and while agent access is on, the token is also in `agent.json` in the app's config
folder; Weile relies on disk encryption. Reports that only restate this are out of scope.

## Sync between devices

**What it relies on**

- Nothing listens unless sync is turned on and not paused. Then one TCP port is open on all network
  interfaces (47332 in TEST, 47333 in DEV builds). For the search it also takes part in mDNS: UDP port
  5353, multicast in the local network, shared with the system's own service.
- TLS 1.3 only. Both sides present a self-signed Ed25519 key; a device is recognised by the SHA-256
  fingerprint of that key, never by name or address. A key that is not paired is rejected before a
  single sync message is read.
- The private key is only in the system keychain, one per library and device ID. It is never written
  to the database, a file, a backup, an error text or the diagnostics.
- **Pairing happens only on request:** a device accepts it for five minutes after "Add device" was
  pressed there, once. Both people then compare a six-digit code. One side commits to its random
  value before it sees the other's, so a man in the middle has a single attempt (1 in 10^6); the
  comparison is what protects against him, so a code confirmed unread protects nothing.
- **Discovery (mDNS) is unauthenticated.** Names, addresses and "has the same library" in the device
  list are claims anyone in the network can make. They are only used for display and as addresses to
  try; the pinned key or the code decides.
- **Removing a device is final** and applies to the whole group: the key can never come back, only a
  new key with a new pairing.

**What a stranger in the same network can do**

- See that Weile runs: the announcement has the device name, a random device ID, a hash of the
  library ID, the port and the build type. The hash does not reveal the library ID, but it is the same
  on all devices of the group, so they can be recognised as belonging together.
- Announce made-up devices, crowd out real ones in the list, or stop them from being found. Typing the
  address still works. The records `mdns-sd` keeps have no size limit of their own, only an expiry.
- Open connections. They count as rejected and are shown in the view; at most 16 may be unfinished at
  a time. While "Add device" is open, a stranger can make a code appear or keep the one pairing slot
  busy.

**What a stranger cannot do:** read or change notes, attachments or settings, join without someone
confirming the code on this device, or put text of their own on the screen, except a device name (at
most 64 characters) and a version (at most 32), both stripped of control characters.

**What a paired device can do**

- Read and change the whole library, including history and trash. It is trusted with the content by
  design. What it sends is checked (size limits, clocks more than a day ahead, duplicate block IDs),
  which guards against faults, not against malice.
- Remove any other device for good: removal records are not signed. This also holds for a stolen
  device until it is removed itself. **If a paired computer is lost, remove it on another one.** That
  ends its access to later changes; what it already has stays on it.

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
