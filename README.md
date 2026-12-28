# Bellboard

See every coding agent on your computer in one window: which one is working, which one is waiting for you, which one is done. Answer it, open it, or stop it there.

It tells you when one needs you, also when the window is closed. It works with the agents you already have open, changes none of their settings, opens no port, and sends none of your data anywhere.

**macOS and Windows. Free and open source.**

![Bellboard: filter the board, read a conversation, open an agent, answer its question with one click, refuse a command, remove a stalled session](media/demo.gif)

<sub>The projects are samples. The agent in the terminal is the real Claude Code. Waiting time is shortened.</sub>

## Install

| | Download | |
|---|---|---|
| **macOS** 12 or later, Apple silicon and Intel | [Bellboard-macOS.dmg](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-macOS.dmg) | Signed, and checked by Apple. Open it and drag Bellboard to Applications. |
| **Windows** 10 or later | [Bellboard-Windows-Setup.exe](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-Windows-Setup.exe) | Not signed yet, so Windows warns you: choose **More info**, then **Run anyway**. |

You also need at least one of the [tools below](#tools). When a new version is out, an "Update" button appears in the window and in the icon's menu, and one click installs it. (Versions before 0.3 do not have this yet: please download once more.)

## How to use it

1. **Open Bellboard.** Agents that are already running in any terminal show up by themselves.
2. **Look at the lamps.** Green works, orange waits for you, red has stalled. Click a number at the top to see only those, or search.
3. **Click an agent.** Read its conversation, bring its own terminal window to the front, or move the session into Bellboard.
4. **New agent.** Choose a tool and a folder. The tool's own program starts in a real terminal inside the window, or in your own terminal app.
5. **Answer.** An agent that waits for you comes up at the top, the longest wait first. For Claude Code and Codex inside Bellboard you see the whole question there, and one click answers it, allows a command, or refuses it.
6. **Close the window** and let them work. Bellboard stays in the menu bar (Windows: the notification area) with the number of agents that wait, and sends a notification when one needs you. When you come back, it lists what finished while you were away.
7. **Past** lists your earlier conversations in Claude Code, Codex and Antigravity. Search, read, and go on with one.
8. **Stop** what should not run, and remove background sessions that stalled long ago. The tool keeps the conversation.

## Accounts and use

- **How much is used:** the icon's menu and the window show the limits of your plans in Claude Code, Codex and Antigravity; the window also says when they start again. On a Mac you can have them beside the icon in the menu bar as well.
- **Several accounts:** for Claude Code and Codex you can add another account, for example to keep work and private apart. Each has a folder of its own, such as `~/.claude-work`, through the tool's own setting for it: [`CLAUDE_CONFIG_DIR`](https://code.claude.com/docs/en/authentication.md#log-in-with-multiple-accounts) or [`CODEX_HOME`](https://learn.chatgpt.com/docs/config-file/config-advanced). You sign in on the tool's own screen. Folders with such names that you have already are found.
- **Sign in:** Settings, under Agents, has a "Sign in" button for each tool whose maker says how. It runs the tool's own command, such as `codex login`, in a terminal in the window. What you type there goes to that tool only.
- **[claude-swap](https://pypi.org/project/claude-swap/):** agents that it has started are on the board. Its accounts are not offered for new agents, because claude-swap renews those sign-ins itself, and two programs that do so can sign each other out.
- **Changing accounts:** choose the account for new agents in the icon's menu or in the window, or for one agent when you open it. A Claude Code conversation can go on with another account, after you say yes, and stays with it. If you delete the folder of the account you chose, new agents get the usual one again.

Bellboard never reads, copies or moves a sign-in, and never changes accounts by itself. Several accounts are not a way around a maker's limits; the terms of each maker apply.

Claude Code tells its limits only to the sessions themselves, so its numbers appear after the first answer in a session that was opened in Bellboard. A project with a status line of its own gives none; on Windows that is also so when you have one yourself.

## On your phone

Bellboard has no server, so it uses what the makers offer. You need nothing else on your computer.

- **Claude Code:** tick "Also use it from my phone" when you open an agent, or press "Continue on phone" on one that is idle. It then shows up in the Claude app under Code, where you can also answer its questions. Type `/remote-control` in its terminal for a QR code. This is Claude's own [Remote Control](https://code.claude.com/docs/en/remote-control); it needs a Claude subscription, not an API key.
- **Antigravity:** the same two buttons turn on its own [Remote Control](https://antigravity.google/docs/remote-control).
- **GitHub Copilot:** "Continue on phone" above its terminal types `/remote on` for you, and you press Enter: Bellboard cannot see whether Copilot is asking something at that moment. It is Copilot's own [remote control](https://docs.github.com/en/copilot/how-tos/copilot-cli/use-copilot-cli/steer-remotely), and has to be allowed once in Copilot, under `/environments`.
- **Codex:** the phone connection is set up in the [ChatGPT desktop app](https://learn.chatgpt.com/docs/remote-connections), not from here.

It is off until you turn it on, for each agent. While it is on, the conversation goes through the maker's servers. Your computer has to stay on and awake.

## What it does and does not do

- **Only the makers' own programs.** Bellboard starts `claude`, `codex`, `agy` and the others exactly as you would, with your own account and settings. It never talks to a model itself. It adds to a command only the tool's own way to go on with a session, its own phone connection when you ask for it, and for Claude Code [a hook that does nothing and a status line](SECURITY.md#what-it-can-do), for that session only, so that its questions and limits can be shown. Your own status line still appears.
- **Nothing to set up.** It changes no tool's settings. It reads the records your tools already keep and the list of running programs.
- **Only on your computer.** No server, no Bellboard account, no tracking. It asks GitHub when it starts and once a day whether there is a new version, and every five minutes it asks the tools' own programs how much of your plan is used. You can turn off both. [What it reads and writes](SECURITY.md#what-it-can-do).
- **It does not guess.** When it is not certain what a session is doing, the board says so.
- **It never answers for you.** There is no automatic approval, and there will not be.
- **It stays small.** It does not manage worktrees or show diffs. Other good tools do.

It follows the light or dark look of your system, in English and 繁體中文.

## Tools

| Tool | State and current step | Subagents | Conversation | Context meter | Questions |
|---|---|---|---|---|---|
| Claude Code | yes | yes | yes | yes | yes, in Bellboard |
| Codex | yes | yes | yes | yes | approvals, in Bellboard |
| Antigravity (`agy`) | yes | | yes | | shown, answered in its terminal |
| Grok Build, Gemini CLI, GitHub Copilot, Cursor, Muse Code, OpenCode, Qwen Code, Amp, Droid, Kiro, Crush, Goose, Aider, and your own | that it is open, where, and for how long | | | | in its terminal |

All of them can be opened, used and stopped in Bellboard. Good to know:

- **Your own agent:** Settings, under Agents, "Add an agent": a name and the command that you type for it. It needs no code. It shows as waiting for you when it rings the terminal bell or reports its state in a terminal of Bellboard.
- **The Codex app:** on a Mac, conversations that OpenAI's desktop app has open are on the board while they work and for an hour after. You can read them here, and answer them there. On Windows the system does not say which ones are open, so they are not shown.
- Codex, Antigravity and others report in their terminal that they wait for you, through an open standard ([OSC 7501](https://www.superlogical.com/rex/docs/build/program-status)). Bellboard hears that, or a plain terminal bell, from agents that run inside it. They do not write it down, so for a Codex or Antigravity session in another terminal the board shows "working" at that moment.
- For a Claude Code session outside Bellboard the board always shows that it waits for you. What it asks can be shown only when your Claude Code has a `PreToolUse` hook, because otherwise it writes the question down after the answer.
- On Windows the limits of Claude Code are not shown when you have a status line of your own, or when the path of your user folder has a space or special letters in it.
- Notifications come only while you are not looking at the window. Your system asks once whether it may show them. You can turn them off, or also get one when an agent is done.
- The tools in the last row were added by the name of their command, and most have not been tried with the real program yet. If one does not show up, please [tell us](../../issues/new/choose).
- Agents that run inside Bellboard go on when you close its window, and end when you quit it. It asks first.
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

**安裝**：[macOS 版](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-macOS.dmg)已簽名並經 Apple 檢查。[Windows 版](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-Windows-Setup.exe)尚未簽名，第一次開啟時請選「其他資訊」，再選「仍要執行」。有新版本時，視窗和圖示的選單會出現「更新」，按一下便會安裝。（0.3 之前的版本未有這個功能，請再下載一次。）

**使用方法**

1. 開啟 Bellboard。在任何 Terminal 執行中的 agent 會自動出現。
2. 看燈號：綠色是執行中，橙色是等待你，紅色是已停滯。點選上方的數字可以篩選。
3. 點選一個 agent，閱讀它的對話、跳到它的視窗，或把它移到 Bellboard 內繼續。
4. 按「開新 Agent」，選擇工具和資料夾，便會在視窗內的真正 Terminal 開啟。
5. 有 agent 等待你時，會在最上方彈出，等得最久的排最先。在 Bellboard 內執行的 Claude Code 和 Codex，按一下便可回答或批准。
6. 可以關閉視窗讓 agent 繼續執行。Bellboard 會留在選單列（Windows 是通知區域），顯示有多少個 agent 等你，並在需要你時發出通知。回來時會列出你離開期間完成了甚麼。
7. 「以前的對話」列出 Claude Code、Codex 和 Antigravity 的舊對話，可以搜尋、閱讀和繼續。
8. 可以停止不需要的 agent，或移走早已停滯的 session。對話會由工具保留。

**帳戶與用量**：圖示的選單和視窗會顯示 Claude Code、Codex 和 Antigravity 的計劃用量，以及何時重設；在 Mac 亦可以直接顯示在選單列。Claude Code 和 Codex 可以加入多個帳戶，例如把工作和私人分開：每個帳戶有自己的資料夾（例如 `~/.claude-work`），使用的是工具官方的設定，登入只在工具自己的畫面進行。你可以選擇新 agent 使用哪個帳戶，Claude Code 的對話也可以在你確認後用另一個帳戶繼續。Bellboard 不會讀取或搬動登入資料，也不會自行轉換帳戶。多個帳戶不是用來繞過限額的，請遵守各公司的條款。Claude Code 的用量要在 Bellboard 內開啟的 session 收到第一個回覆後才會顯示。

**用手機操作**：Bellboard 沒有伺服器，所以使用各工具官方的手機連線。開新 agent 時剔選「同時可以用手機操作」，或在閒置的 agent 按「用手機繼續」，然後在手機的 Claude app 開啟 Code 分頁。在它的 Terminal 輸入 `/remote-control` 可以看到 QR code。Antigravity 的做法一樣；Codex 要在 ChatGPT 桌面程式內設定。預設是關閉的；開啟期間，對話內容會經過該公司的伺服器，電腦亦要保持開啟。

Bellboard 只會執行各工具原本的程式，使用你自己的帳戶，不會更改它們的設定。Bellboard 只在你的電腦上讀取資料，不會傳送你的任何資料，也不會代你批准任何要求。它在開啟時和每日向 GitHub 查詢一次有沒有新版本，並每五分鐘請各工具自己的程式查詢用量；兩項都可以在設定關閉。

## Licence

[MIT](LICENSE). The libraries inside keep their own licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Bellboard is an independent project. Claude Code, Codex, Antigravity and the other names belong to their makers, who have no part in it.
