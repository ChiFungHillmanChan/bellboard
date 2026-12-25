# Agent Hub

See every coding agent running on your computer in one window, and open new ones.

Made for people who work with several agents at once: which one is working, which one is waiting for you, which one is done.

macOS and Windows. Written in Rust with [Tauri](https://tauri.app).

## What it does

- **One board for all your agents**, grouped by project, refreshed every second.
- **Opens a new agent** in the folder you choose. It starts the maker's own program in your own terminal, with your own account and settings. Agent Hub adds nothing to the command and never talks to a model itself.
- **Runs only on your computer.** No server, no account, no tracking. It reads the records your tools already keep and sends nothing anywhere.
- Follows the light or dark look of your system. English and 繁體中文.

## Tools

| Tool | On the board |
|---|---|
| Claude Code | working, waiting for you or idle; what it is doing; its subagents |
| Codex | working or idle; what it is doing; its subagents |
| Antigravity (`agy`) | working or idle; what it is doing |
| Grok Build, Gemini CLI, GitHub Copilot, Cursor, OpenCode, Qwen Code, Amp, Droid, Kiro, Crush, Goose, Aider | that it is open, where, and for how long |

Codex and Antigravity do not record when they are waiting for an approval, so the board shows them as working at that moment. The tools in the last row were added by the name of their command; most have not been tried with the real program yet. If one does not show up, please open an issue.

## Install

There is no signed download yet. Each run of the [build workflow](../../actions/workflows/build.yml) keeps an installer for macOS (Apple silicon) and Windows. They are not signed, so the system warns you the first time you open them.

To build it yourself you need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org):

```sh
npx @tauri-apps/cli@2 build
```

## Development

```sh
cargo test -p agent-hub-core          # the core
node --test tests/web/*.test.js       # the page
cargo run -p agent-hub                # the app
node tests/demo-home.mjs              # a folder of fake sessions; the file explains how to use it
```

- `core/` finds and reads the agents. No window code.
- `app/` is the window, and the three commands the page may call.
- `web/` is the page: plain HTML, CSS and JavaScript, no build step.

To add a tool, add one line to `core/src/tools.rs`.

## 繁體中文

在一個視窗看到電腦上所有正在執行的 AI coding agent：誰在工作、誰在等待你、誰已完成；也可以在這裏開新的 agent。

Agent Hub 只會開啟各工具原本的程式，使用你原有的帳戶和設定。所有資料只在你的電腦讀取，不會傳送到任何地方。支援 macOS 和 Windows。
