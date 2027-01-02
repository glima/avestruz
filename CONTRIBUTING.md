# Contributing to Avestruz

What a change has to pass, and how its commit is written. How the code
is laid out, and why, is in the guide: `just doc-open`, then
`guide::architecture` and `guide::decisions`.

## Reporting a bug, or asking for something

Bugs and requests go to the
[issue tracker](https://github.com/glima/avestruz/issues), in English.
For a bug, say which release or commit you run, what you did, what you
expected and what happened instead; the applet's log is in the journal
(`journalctl --user -t cosmic-panel`), and Settings can make it say more.

A security problem does not go there: see [`SECURITY.md`](./SECURITY.md).

## Proposing a change

Changes come as pull requests against `main`, one concern each. The
maintainer reviews them, and CI has to pass. For anything large, open an
issue first: it is cheaper to agree on the direction before the code.

A pull request lands by being rebased onto `main`: its commits go in as
they are, in a straight line. Squashing and merge commits are turned off,
since the release notes are written from each commit's own message.

## Tests

New behaviour comes with tests, in the same change: unit tests beside the
code they test. A fix comes with a test that fails without it. Code that
reads what a stranger wrote (a note, a page, what a relay says of
itself) is also given to a fuzz target (`just fuzz`), which GitHub runs
when that code changes.

The code is formatted by rustfmt as [`rustfmt.toml`](./rustfmt.toml)
says, and has to pass clippy with warnings as errors and the lints in
[`Cargo.toml`](./Cargo.toml): production code does not `unwrap`,
`expect`, `panic!` or index.

## Before a change goes in

```sh
just check   # formatting, clippy, complexity, unused dependencies, commit messages, the docs and their diagrams, licences, advisories
just test    # the tests
```

Both run on GitHub for every push to `main` and every pull request
(`.github/workflows/ci.yml`), with every tool `just check` would skip
installed. What each step of `just check` holds to is listed in
`guide::testing`.

## Commit messages

**[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) are
required.** The history is uniform and stays that way:

```
type(scope): imperative summary, lowercase, no trailing period

Body explaining what was wrong and why this is the fix, wrapped at 72
columns. Findings and measurements belong here — they are the part that
survives.

BREAKING CHANGE: only when a user has to do something differently.
```

- **Types**: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`,
  `ci`, `chore`, `style`, plus `security`, `deps`, `packaging`, `license` and
  `release`. That list is [`cog.toml`](./cog.toml), and it is checked: `just
  check` runs `cog check --from-latest-tag`, so an unknown type or a
  non-conventional subject fails the build. Each type also has a section in
  [`cliff.toml`](./cliff.toml), so anything that passes the check appears in
  the release notes. A `!` before the colon marks a breaking change, pairs
  with a `BREAKING CHANGE:` trailer, and earns its own section.
- **Scopes** are the area touched, not the file: `auth`, `feed`, `thread`,
  `compose`, `keys`, `video`, `media`, `relays`, `zap`, `ui`, `deps`,
  `audit`, `i18n`.
- **Bodies matter more than summaries.** Say what the behaviour was, what it
  is now, and how you know — an error message, a measured number, a relay's
  answer. "Fix bug" tells the next reader nothing; the commit is where the
  evidence lives.
- **One concern per commit.** Formatting churn goes in its own `style:`
  commit so it doesn't bury a fix.

## Releases

A tag `vX.Y.Z` on `main` is a release: `.github/workflows/release.yml`
builds the packages and writes the release notes from the commits since
the release before, a section for each type of commit.
