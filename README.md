# Agent Hub

See every coding agent running on your computer in one window, and open new ones.

Made for people who work with several agents at once: which one is working, which one is waiting for you, which one is done.

macOS and Windows. Written in Rust with [Tauri](https://tauri.app).

## What it does

- **One board for all your agents**, grouped by project, refreshed every second. Filter by state or tool, or search.
- **Questions come to you.** When Claude Code asks something or wants a permission, the question appears at the top. For agents that run inside Agent Hub you answer with one click.
- **A terminal in the window.** A new agent runs in a real terminal inside Agent Hub, or in your own terminal app if you prefer.
- **Read along or jump there.** Click an agent that runs somewhere else to read its conversation, bring its terminal window to the front, or move the session into Agent Hub.
- **Stop what should not run**, including background sessions that stalled long ago. Conversations are kept by the tool.
- **Meters** for the context of each session, and for your Codex plan.
- **Only the makers' own programs.** Agent Hub starts `claude`, `codex`, `agy` and the others exactly as you would, with your own account and settings. It adds no options, except the tool's own way to go on with a session, and it never talks to a model itself.
- **Runs only on your computer.** No server, no account, no tracking. It reads the records your tools already keep and sends nothing anywhere.
- Follows the light or dark look of your system. English and 繁體中文.

## Tools

| Tool | State and current step | Subagents | Conversation | Context meter | Questions |
|---|---|---|---|---|---|
| Claude Code | yes | yes | yes | yes | yes |
| Codex | yes | yes | yes | yes | in its terminal |
| Antigravity (`agy`) | yes | | yes | | in its terminal |
| Grok Build, Gemini CLI, GitHub Copilot, Cursor, OpenCode, Qwen Code, Amp, Droid, Kiro, Crush, Goose, Aider | that it is open, where, and for how long | | | | in its terminal |

All of them can be opened, used and stopped in Agent Hub. Good to know:

- Codex and Antigravity do not record that they wait for an approval, so the board shows them as working at that moment.
- When it is not certain which session belongs to which program, the board says "open" instead of guessing.
- The tools in the last row were added by the name of their command, and most have not been tried with the real program yet. If one does not show up, please open an issue.
- Agents that run inside Agent Hub end with it. It asks first, except when you quit from the Dock or log out.
- On Windows a program cannot be asked to end from outside, so Stop ends it at once. The conversation up to that point is kept.

## Install

There is no signed download yet. Each run of the [build workflow](../../actions/workflows/build.yml) keeps an installer for macOS (Apple silicon) and Windows. They are not signed, so the system warns you the first time you open them.

To build it yourself you need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org):

```sh
npx @tauri-apps/cli@2 build
```

## Development

```sh
cargo test                            # the core, and the app's commands
node --test tests/web/*.test.js       # the page
node tests/page.mjs                   # the page in Chrome: clicks and keys reach the right agent
cargo run -p agent-hub                # the app
node tests/demo-home.mjs              # a folder of fake sessions; the file explains how to use it
```

- `core/` finds and reads the agents. No window code.
- `app/` is the window, the terminals in it, and the commands the page may call.
- `web/` is the page: plain HTML, CSS and JavaScript, no build step. The terminal is [xterm.js](https://xtermjs.org) (MIT), in `web/vendor`.

To add a tool, add one line to `core/src/tools.rs`.

## 繁體中文

在一個視窗看到電腦上所有正在執行的 AI coding agent：誰在工作、誰在等待你、誰已完成。

- agent 有問題或需要批准時，會在最上方彈出，可以直接選擇答案。
- 可以在視窗內開啟真正的 Terminal，閱讀其他 Terminal 內 agent 的對話，或跳到它的視窗。
- 可以停止任何 session，包括早已停滯的背景 session；對話會由工具保留。
- 可以按狀態和工具篩選、搜尋，並看到上下文用量。

Agent Hub 只會執行各工具原本的程式，使用你原有的帳戶和設定。所有資料只在你的電腦讀取，不會傳送到任何地方。支援 macOS 和 Windows。
