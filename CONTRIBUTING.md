# Contributing to Weile

Thanks for your interest in Weile! Bug reports, ideas and pull requests all help shape the app.

Everyone taking part is expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Where to share what

- **Bugs** → GitHub Issues
- **Ideas and feature requests** → GitHub Issues
- **Security problems** → privately, see [SECURITY.md](SECURITY.md); never in a public issue

Also welcome: feedback on the documentation (including the English translation) and testing on
platforms we could not test. Many things are only verified on Linux; see
[docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md) for what is unverified on macOS and Windows.

## Language

Please write issues and pull requests in **English**. The app's user interface is currently
German only; an English UI is planned ([docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md), F24). When you
refer to something in the app, quoting the German label is fine and helps us find it.

## Reporting a bug

Before opening an issue, please check whether it is already listed in the existing issues or in
[docs/OPEN_ITEMS.md](docs/OPEN_ITEMS.md), which records known weaknesses and untested areas.

A good bug report contains:

- **What you did**, step by step, and **what you expected**.
- **What happened instead**, with error messages, screenshots or screen recordings if useful.
- **Your system:** operating system and version (on Linux also the desktop environment and
  whether you use X11 or Wayland), and the Weile version or the CI build you installed.
- Whether it happens **every time** or only sometimes.

Please **do not attach your database** (`weile.db`) or exports: they contain your notes and the
contact details of other people. If the problem depends on specific content, try to reproduce it
with a fresh library and made-up notes.

## Suggesting a feature

Open an issue that describes the **problem** you want to solve, not only the solution you have
in mind. Weile has a deliberate focus: time is the point of reference, and everything stays local.
Sync between a person's own computers in the same network is in scope and exists in test builds (DEV
and TEST) so far; a server, an account or a multi-user mode is not
([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), sections 1 and 6.21). Suggestions that change that focus are
welcome as a discussion, but may be declined.

## Pull requests are welcome

A few things to keep in mind before opening one:

- Bug fixes are always great, and small improvements are great too.
- For bigger features, please **open an issue first** and wait for a reply before building, so
  that your work fits the direction of the app.
- Keep pull requests small, focused and easy to review; avoid bundling unrelated refactors.
- Include a short explanation of the problem and your solution, and how you tested it.

How the project works:

- Logic belongs in the Rust core (`crates/weile-core`) and is covered by tests there; the
  frontend stays thin ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), section 3).
- BlockNote is only used inside `src/editor/`. The `@blocknote/xl-*` packages (GPL or paid) are
  not used.
- Every change keeps the checks of the README and CI green: `cargo test --workspace`,
  `cargo clippy`, `cargo fmt`, `npm test`, `npm run typecheck`.
- Commit messages are in English and follow the existing style, e.g. `fix(backups): …`,
  `docs: …`.
- Documentation is part of a change: decisions go into `docs/ARCHITECTURE.md` or `docs/UI.md`,
  and anything missing or not verified goes into `docs/OPEN_ITEMS.md`.

Requirements, commands and tests for building locally are described in the
[README](README.md#development).

## License of contributions

Weile is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE). By
submitting a pull request, you agree that your contribution is licensed under the same license.
You keep the copyright to your work; there is no separate contributor agreement to sign.

## Thank you

Weile gets better because people try it, report what's broken, suggest what's missing and
contribute improvements. Thanks for helping build it.
