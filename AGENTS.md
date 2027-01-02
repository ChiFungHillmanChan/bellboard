# For coding agents

How to work in this repository, for any agent that changes it. It says nothing about what the app does: that is in [README.md](README.md). What the app must never do, and what it may cost to keep open, is in [CONTRIBUTING.md](CONTRIBUTING.md): read "What stays true" there before a change.

## Structure

| Folder | What is in it |
|---|---|
| `core/` | Finds and reads the agents, opens and ends them. One module for each subject, one line for each tool in `tools.rs`. No window code, and no network. |
| `app/` | The window (Tauri 2): the terminals, the icon's menu, updates, and the commands that the page may call. `mac.rs` and `win.rs` hold what only one system has. |
| `web/` | The page: plain HTML, CSS and ES modules. No build step, no framework. `vendor/xterm` is xterm.js and its `addon-webgl`, unchanged. |
| `tests/` | `page.mjs` plays scenes in Chrome. `app.mjs` runs the tests of the app's commands, many at once. `web/*.test.js` are the page's unit tests. `demo-home.mjs` builds a folder of made-up sessions, and `smoke.mjs` reads it with the real code. `cost.mjs` measures what the real window costs (Mac only). |
| `scripts/` | `release.sh` makes a release from a green build. `latest.mjs` writes what the updater reads. `notices.mjs` writes `THIRD-PARTY-NOTICES.txt`. |

`docs/`, `demo/` and `.superpowers/` are private and ignored by git. Never commit them.

## Code standard

- Write as the code around it does: compact, with plain words for names. No formatter is run over this code, so do not reformat a file; change only the lines of your change.
- A comment says why, in plain English and whole sentences. None repeats the code.
- The core does not panic: no `unwrap`, `expect` or `panic!` outside tests. What cannot be known is an empty answer or `None`, never a guess.
- An error travels as a short code (`&'static str`, such as `"schedulesUnread"`), and the page translates it under `error.*`.
- Every sentence that a user reads is in `web/i18n.js`, in `en` and in `zh`, with exactly the same keys. `zh` is 書面語 as in Hong Kong, never 專案, 代理, 會話, 子代理 or 終端機.
- Text from a session, a folder, an account or a schedule enters the page through `textContent` only (`el` and `put` in `web/dom.js`). Never `innerHTML`.
- Code for one system sits behind `cfg`. A file that an older version wrote still loads: a missing key means its default, and a damaged file is left as it is.
- No new library unless the change needs it. After any change to `Cargo.lock`, run `node scripts/notices.mjs`.
- In the page, no animation runs for ever, and nothing draws while the window is hidden. Light and dark, reduced motion, and every control reachable by keyboard with a focus ring that can be seen.
- Shortcuts use `Cmd` on a Mac and `Ctrl+Shift` on Windows. Only Settings is `Cmd+,` and `Ctrl+,`.

## Tests

- **Rust:** `#[cfg(test)] mod tests` at the end of the file that it tests. The app's commands are tested in `app/src/tests.rs`, called the way the page calls them. The name of a test is the sentence that it proves: `a_file_that_cannot_be_read_now_is_not_an_empty_one`. A `///` line above it says why that matters, when the name does not.
- **The page's units:** `tests/web/<module>.test.js`, with `node:test` and `node:assert/strict`: `test("<what holds>", () => { … })`.
- **The page's scenes:** `await scene("<a sentence that says what must hold>", async () => { … })` in `tests/page.mjs`. `node tests/page.mjs <words>` plays only the scenes with these words in their name. A scene waits until the thing itself holds, never for a fixed time, and it pins the colour scheme and reduced motion itself. What has to come soon after something else is in the same `run` with it: between two of them a slow computer can take any time.
- **Stand-ins only.** No test starts a real tool, and none has a real name, path or conversation: see `core/src/testkit.rs`, the stand-ins at the top of `app/src/tests.rs`, and `tests/demo-home.mjs`. `BELLBOARD_DATA_DIR` names the data folder in a test. A stand-in for Claude Code ends at once for all that the app asks by itself (`agents`, `--version`, `auth`, `-p`): one that does not know a question takes it for a new session.
- A fix begins with a test that fails without it.

## Checks

```sh
cargo test --locked -p bellboard-core
node tests/app.mjs                  # the app's commands. `cargo test -p bellboard` runs the same tests one after another
cargo clippy --locked --all-targets -- -D warnings
node --test tests/web/*.test.js
node tests/page.mjs                 # needs Chrome. BELLBOARD_AT_ONCE=4 plays four scenes at once
node scripts/notices.mjs --check
# after a change to cfg(windows) code in core/, on a computer that is not Windows:
cargo check --locked --target x86_64-pc-windows-msvc -p bellboard-core --all-targets
```

The run that counts is GitHub's, on a Mac and on Windows, at every push (`.github/workflows/build.yml`). What needs a Mac with Apple silicon runs beside it (`mac.yml`): the build watches that run, starts it again when GitHub gives it no machine, and is green only when it is. Quote the counts when you report: "0 passed" is no pass. `main` takes a change only through a pull request with both builds green.

A commit is built once, at its push, and the pull request shows the checks of that build. A change of `.md` files only builds nothing, so it makes no app that could be released.

## Commits and releases

- A commit is small. Its subject is one plain sentence that says what the change does, like the ones in the log.
- Push, merge and release only when the owner asks.
- `CHANGELOG.md` gets its section before a release: `scripts/release.sh` stops without it.
- **After a release, always, in the same piece of work:** bring `README.md` up to what was released (what the app does now, and what was never tried), and bring this file, and a `CLAUDE.md` if there is one, up to the code. These two stay short: structure, code standard, the format of tests, checks. No feature gets a line in them.
