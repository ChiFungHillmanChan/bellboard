# Contributing

Bug reports and pull requests are welcome. For a larger change, please open an issue first.

## What stays true

- **Only the makers' own programs.** Bellboard starts each tool's real command with the user's own account and settings. It never talks to a model and never wraps a tool in its own agent loop.
- **Only on this computer.** No server, no Bellboard account, no tracking. The only network requests are the question to GitHub about a new version, at the start and once a day, which can be turned off, and the download of that version when the user clicks for it.
- **Accounts stay with their makers.** Several accounts only through a tool's own, documented setting. No sign-in page of our own, no copying of sign-ins, no change of account that the user did not ask for, and only documented ways to learn how much is used.
- **It never reads secrets**: no key files, no login files of any tool. It does not write to a tool's folder or change its settings.
- **It does not guess.** When it is not certain what a session is doing, it says so.
- **Text from a session is never HTML.** It enters the page through `textContent` only.
- **It starts no agent that the user has not set up.** By itself it starts an agent only for a schedule or from the line, and writes that into its log. It never answers a tool's question.
- **It costs little to keep open.** See below.

## The budget

This is the most that the app may use, in percent of one core of an Apple-silicon laptop, in a release build and with the agents of `tests/demo-home.mjs`:

| | App | Page | GPU |
|---|---|---|---|
| The window is in front, and nothing happens | 1.5 | 1.5 | 1 |
| Six agents in the window write 100 lines a second each, none of them on the screen | | 1.5 | 1 |

With the window hidden it is 1 for all of it together. These are the numbers of the app and its window, without the tools' own programs that it runs. A program that writes as fast as it can has limits too: 700 MB for the page with long lines and 550 MB with short ones, and all drawn within a second after its end or after Ctrl+C.

If your change draws something, looks for something regularly or touches the terminals, please measure before and after it, on a Mac with an unlocked screen:

```sh
cargo build --release --locked -p bellboard
node tests/cost.mjs --check                 # the window in front
node tests/cost.mjs --check --case hidden   # also: busy, busy-shown, flood, flood-lines
```

It opens the app with made-up agents, waits, and prints what each part has used. On Windows it measures nothing.

## Add a tool

To use a tool of your own you need no code: add it in Settings, under Agents.

For a tool that everybody should find, one line in `core/src/tools.rs` is enough for it to show up, open and stop. Its command to sign in has a table of its own there: put one in only when the maker, or the program's own help, says it. Showing its current step needs a reader for its records; `core/src/codex.rs` and `core/src/antigravity.rs` are examples.

## Before you open a pull request

```sh
cargo test -p bellboard-core
node tests/app.mjs                 # the app's commands
node --test tests/web/*.test.js
node tests/page.mjs                # needs Chrome
node scripts/notices.mjs           # after a change to Cargo.lock
```

GitHub runs the same tests on a Mac and on Windows, except for those of the app's commands (`app/src/tests.rs`), which run on the Mac only. `main` takes changes only through a pull request, and only when both builds are green. Please do not put real conversations, names or paths into tests; make them up, as `tests/demo-home.mjs` does.

By contributing you agree that your work is under the [MIT License](LICENSE).
