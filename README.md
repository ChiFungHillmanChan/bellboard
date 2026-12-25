# Bellboard

See every coding agent on your computer in one window: which one is working, which one is waiting for you, which one is done. Answer it, open it, or stop it there.

It works with the agents you already have open. It changes none of their settings, opens no port, and sends nothing anywhere.

**macOS and Windows. Free and open source.**

![Bellboard: filter the board, read a conversation, open an agent, answer its question with one click, refuse a command, remove a stalled session](media/demo.gif)

<sub>The projects are samples. The agent in the terminal is the real Claude Code. Waiting time is shortened.</sub>

## Install

| | Download | |
|---|---|---|
| **macOS** 12 or later, Apple silicon and Intel | [Bellboard-macOS.dmg](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-macOS.dmg) | Signed, and checked by Apple. Open it and drag Bellboard to Applications. |
| **Windows** 10 or later | [Bellboard-Windows-Setup.exe](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-Windows-Setup.exe) | Not signed yet, so Windows warns you: choose **More info**, then **Run anyway**. |

You also need at least one of the [tools below](#tools). Bellboard does not check for updates by itself; new versions are on the [releases page](https://github.com/ChiFungHillmanChan/bellboard/releases).

## How to use it

1. **Open Bellboard.** Agents that are already running in any terminal show up by themselves.
2. **Look at the lamps.** Green works, orange waits for you, red has stalled. Click a number at the top to see only those, or search.
3. **Click an agent.** Read its conversation, bring its own terminal window to the front, or move the session into Bellboard.
4. **New agent.** Choose a tool and a folder. The tool's own program starts in a real terminal inside the window, or in your own terminal app.
5. **Answer.** When Claude Code waits for you, it comes up at the top. For an agent inside Bellboard you see the whole question there, and one click answers it, allows a command, or refuses it.
6. **Stop** what should not run, and remove background sessions that stalled long ago. The tool keeps the conversation.

## What it does and does not do

- **Only the makers' own programs.** Bellboard starts `claude`, `codex`, `agy` and the others exactly as you would, with your own account and settings. It never talks to a model itself. It adds two things to a command at most: the tool's own way to go on with a session, and for Claude Code [a hook that does nothing](SECURITY.md#what-it-can-do), for that session only, so that its questions can be shown.
- **Nothing to set up.** It changes no tool's settings. It reads the records your tools already keep and the list of running programs.
- **Only on your computer.** No server, no account, no tracking, no network requests. [What it reads and writes](SECURITY.md#what-it-can-do).
- **It does not guess.** When it is not certain what a session is doing, the board says so.
- **It stays small.** It does not manage worktrees, show diffs, or run on your phone. Other good tools do.

It follows the light or dark look of your system, in English and 繁體中文.

## Tools

| Tool | State and current step | Subagents | Conversation | Context meter | Questions |
|---|---|---|---|---|---|
| Claude Code | yes | yes | yes | yes | yes, in Bellboard |
| Codex | yes | yes | yes | yes | in its terminal |
| Antigravity (`agy`) | yes | | yes | | in its terminal |
| Grok Build, Gemini CLI, GitHub Copilot, Cursor, OpenCode, Qwen Code, Amp, Droid, Kiro, Crush, Goose, Aider | that it is open, where, and for how long | | | | in its terminal |

All of them can be opened, used and stopped in Bellboard. Good to know:

- Codex and Antigravity do not record that they wait for an approval, so the board shows them as working at that moment.
- For a Claude Code session outside Bellboard the board always shows that it waits for you. What it asks can be shown only when your Claude Code has a `PreToolUse` hook, because otherwise it writes the question down after the answer.
- There is no notification yet: you see a question when you look at the window.
- The tools in the last row were added by the name of their command, and most have not been tried with the real program yet. If one does not show up, please [tell us](../../issues/new/choose).
- Agents that run inside Bellboard end with it. It asks first, except when you quit from the Dock or log out.
- The Windows version is tested by GitHub on a real Windows machine at every change, but nobody has used it by hand with a real agent yet.
- On Windows a program cannot be asked to end from outside, so Stop ends it at once. The conversation up to that point is kept.

## Development

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org).

```sh
npx @tauri-apps/cli@2 build           # the app and its installer
cargo run -p bellboard                # the app, to try a change
cargo test                            # the core, and the app's commands
node --test tests/web/*.test.js       # the page
node tests/page.mjs                   # the page in Chrome: clicks and keys reach the right agent
node tests/demo-home.mjs              # a folder of fake sessions; the file explains how to use it
```

- `core/` finds and reads the agents. No window code.
- `app/` is the window, the terminals in it, and the commands the page may call.
- `web/` is the page: plain HTML, CSS and JavaScript, no build step.

Written in Rust with [Tauri](https://tauri.app); the terminal is [xterm.js](https://xtermjs.org). To add a tool, add one line to `core/src/tools.rs`. More in [CONTRIBUTING.md](CONTRIBUTING.md).

## 繁體中文

在一個視窗看到電腦上所有 coding agent：誰在工作、誰在等待你、誰已完成。可以直接回答、開啟或停止。

![Bellboard 示範：篩選、閱讀對話、開新 agent、一按回答問題、拒絕指令、移走已停滯的 session](media/demo-zh.gif)

**安裝**：[macOS 版](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-macOS.dmg)已簽名並經 Apple 檢查。[Windows 版](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-Windows-Setup.exe)尚未簽名，第一次開啟時請選「其他資訊」，再選「仍要執行」。

**使用方法**

1. 開啟 Bellboard。在任何 Terminal 執行中的 agent 會自動出現。
2. 看燈號：綠色是執行中，橙色是等待你，紅色是已停滯。點選上方的數字可以篩選。
3. 點選一個 agent，閱讀它的對話、跳到它的視窗，或把它移到 Bellboard 內繼續。
4. 按「開新 Agent」，選擇工具和資料夾，便會在視窗內的真正 Terminal 開啟。
5. Claude Code 有問題或需要批准時，會在最上方彈出；在 Bellboard 內執行的 agent，按一下便可回答。
6. 可以停止不需要的 agent，或移走早已停滯的 session。對話會由工具保留。

Bellboard 只會執行各工具原本的程式，使用你原有的帳戶，不會更改它們的設定。所有資料只在你的電腦讀取，不會傳送到任何地方。

## Licence

[MIT](LICENSE). The libraries inside keep their own licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Bellboard is an independent project. Claude Code, Codex, Antigravity and the other names belong to their makers, who have no part in it.
