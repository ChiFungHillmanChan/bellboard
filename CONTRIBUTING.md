# Contributing

Bug reports and pull requests are welcome. For a larger change, please open an issue first.

## What stays true

- **Only the makers' own programs.** Bellboard starts each tool's real command with the user's own account and settings. It never talks to a model and never wraps a tool in its own agent loop.
- **Only on this computer.** No server, no Bellboard account, no tracking. The only network requests are the question to GitHub about a new version, at the start and once a day, which can be turned off, and the download of that version when the user clicks for it.
- **Accounts stay with their makers.** Several accounts only through a tool's own, documented setting. No sign-in page of our own, no copying of sign-ins, no change of account that the user did not ask for, and only documented ways to learn how much is used.
- **It never reads secrets**: no key files, no login files of any tool. It does not write to a tool's folder or change its settings.
- **It does not guess.** When it is not certain what a session is doing, it says so.
- **Text from a session is never HTML.** It enters the page through `textContent` only.

## Add a tool

To use a tool of your own you need no code: add it in Settings, under Agents.

For a tool that everybody should find, one line in `core/src/tools.rs` is enough for it to show up, open and stop. Its sign-in command has a table of its own there; put one in only when the maker or the program's own help says it. Showing its current step needs a reader for its records; `core/src/codex.rs` and `core/src/antigravity.rs` are examples.

## Before you open a pull request

```sh
cargo test
node --test tests/web/*.test.js
node tests/page.mjs                # needs Chrome
node scripts/notices.mjs           # after a change to Cargo.lock
```

GitHub runs the same tests on a Mac and on Windows. Please do not put real conversations, names or paths into tests; make them up, as `tests/demo-home.mjs` does.

By contributing you agree that your work is under the [MIT License](LICENSE).
