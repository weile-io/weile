# Contributing to Weile

Thanks for your interest in Weile! This document explains how you can help right now and what
is not possible yet.

Everyone taking part is expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Current status: issues yes, pull requests not yet

Weile is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE).
Contributions require signing the [Contributor License Agreement](CLA.md) (CLA). You keep the
copyright to your work; the CLA lets the maintainer also offer it under other licenses, for
example in a commercial edition, and guarantees that it always stays available under the
license Weile uses when you contribute. The way to sign it is not set up yet, so **pull requests
cannot be accepted for now**. Please don't spend time on a pull request yet; it will be closed
with a pointer to this section.

What helps a lot already:

- **Bug reports**
- **Ideas and feature requests**
- **Feedback on the documentation**, including the English translation
- **Testing on platforms we could not test.** Many things are only verified on Linux; see
  [docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md) for what is unverified on macOS and Windows.

This section will be updated once signing the CLA is set up.

## Language

Please write issues in **English**. The app's user interface is currently German only; an
English UI is planned ([docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md), F24). When you refer to
something in the app, quoting the German label is fine and helps us find it.

## Reporting a bug

Before opening an issue, please check whether it is already listed in the existing issues or in
[docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md), which records known weaknesses and untested areas.

A good bug report contains:

- **What you did**, step by step, and **what you expected**.
- **What happened instead**, with error messages or screenshots if there are any.
- **Your system:** operating system and version (on Linux also the desktop environment and
  whether you use X11 or Wayland), and the Weile version or the CI build you installed.
- Whether it happens **every time** or only sometimes.

Please **do not attach your database** (`weile.db`) or exports: they contain your notes and the
contact details of other people. If the problem depends on specific content, try to reproduce it
with a fresh library and made-up notes.

## Security issues

Please **do not report security problems in a public issue.** Use *Report a vulnerability* on
the repository's **Security** tab, which sends a private report to the maintainer.

Relevant areas include the local MCP server for AI agents (see
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), 6.9) and the handling of attachments (6.11).

## Suggesting a feature

Open an issue that describes the **problem** you want to solve, not only the solution you have
in mind. Weile has a deliberate focus: time is the point of reference, everything stays local,
and there is no sync or multi-user mode in the current scope
([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), section 1). Suggestions that change that focus are
welcome as a discussion, but may be declined.

## Building and running locally

You are welcome to build Weile and try changes for yourself. Requirements, commands and tests are
described in the [README](README.md#development).

## For when pull requests open up

So that you know what to expect later, this is how the project works today:

- Logic belongs in the Rust core (`crates/weile-core`) and is covered by tests there; the
  frontend stays thin ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), section 3).
- BlockNote is only used inside `src/editor/`. The `@blocknote/xl-*` packages (GPL or paid) are
  not used.
- Every change keeps the checks of the README and CI green: `cargo test --workspace`, `cargo clippy`,
  `cargo fmt`, `npm test`, `npm run typecheck`.
- Commit messages are in English and follow the existing style, e.g. `fix(backups): …`,
  `docs: …`.
- Documentation is part of a change: decisions go into `docs/ARCHITECTURE.md` or `docs/UI.md`,
  and anything missing or not verified goes into `docs/OPEN_ITEMS.md`.
