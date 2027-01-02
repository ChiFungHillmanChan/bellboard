# Bellboard

See every coding agent on your computer in one window: which one is working, which one is waiting for you, which one is done. Answer it, open it, or stop it there.

It tells you when one needs you, also when the window is closed. It works with the agents you already have open, changes none of their settings, opens no port, and sends none of your data anywhere.

**macOS and Windows. Free and open source.**

![Bellboard: filter the board, read a conversation, open an agent, answer its question with one click, refuse a command, remove a stalled session](media/demo.gif)

<sub>The projects are samples. The agent in the terminal is the real Claude Code. Waiting time is shortened.</sub>

## Install

| | Download | |
|---|---|---|
| **macOS** 13.3 or later, Apple silicon and Intel | [Bellboard-macOS.dmg](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-macOS.dmg) | Signed, and checked by Apple. Open it and drag Bellboard to Applications. |
| **Windows** 10 or later | [Bellboard-Windows-Setup.exe](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-Windows-Setup.exe) | Not signed yet, so Windows warns you: choose **More info**, then **Run anyway**. |

You also need at least one of the [tools below](#tools). When a new version is out, the Settings button shows a mark, and "Update" stands in Settings and in the icon's menu. One click installs it, and it asks first when agents run in the window. (Versions before 0.4 do not have this yet: please download once more.)

## How to use it

1. **Open Bellboard.** Agents that are already running in any terminal show up by themselves. While the board is empty, it has a button for each tool that was found on your computer.
2. **Look at the lamps.** Green works, orange waits for you, red has stalled. Click a number at the top to see only those, or search. Filter, beside the tools, also goes by account and by where an agent runs.
3. **Click an agent.** Read its conversation, bring its own terminal window to the front, or move the session into Bellboard.
4. **New agent.** Choose a tool and a folder, and for Claude Code, Codex and Antigravity a first message if you like. The small + beside a folder on the board has chosen that folder already. The tool's own program starts in a real terminal inside the window, or in your own terminal app.
5. **Answer.** An agent that waits for you comes up at the top, the longest wait first. For Claude Code and Codex inside Bellboard you see the whole question there, and one click answers it, allows a command, or refuses it.
6. **Close the window** and let them work. Bellboard stays in the menu bar (Windows: the notification area) with the number of agents that wait, and sends a notification when one needs you. When you come back, it lists what finished while you were away. If you quit Bellboard, the agents inside it end.
7. **Past** lists your earlier conversations in Claude Code, Codex and Antigravity. Search, read, and go on with one.
8. **Stop** what should not run, and remove background sessions that stalled long ago. The tool keeps the conversation.

## Working in the window

- **Message box:** write to an agent under its terminal. Enter sends, Shift+Enter makes a new line. Bellboard types your text on the tool's own input line, and presses Enter only when it sees your text alone there. While it sees that the tool asks something, it types nothing. In a tool that does not report what it is doing, it types only where the input line is certain.
- **An agent in another terminal:** write to an agent of Claude Code, Codex or Antigravity that runs somewhere else in the same box, files included. Send asks you first: then the agent is ended in its own window, the same conversation goes on in Bellboard, and your message is sent once the agent is ready for it. A step in progress is cut off. After Cancel your words are still in the box. To leave the agent where it is, press "Show terminal window" and type there.
- **Files for an agent:** paste a picture of the screen, or files and folders that you copied, into the message box, or drop them on the window. Each stands on a card above the box, and a click shows it larger. The agent gets where they are after your words, as `[attached: …]`. A file stays where it is; what you paste and is no file is kept in Bellboard's own folder for seven days.
- **The conversation:** what an agent wrote has its headings, lists, tables, quotes and code. A block of code has a button that copies it, and a table that is too wide moves by itself. Of many steps that an agent took without a word, the last three are in sight, and a button shows the ones before. A link is shown with its address and cannot be clicked.
- **Subagents:** one line above the terminal says how many an agent has and how many run. It opens into a list, and a click on one shows its conversation beside the terminal, which goes on. ✕ closes it again. In a narrow window it is in front of the terminal. This is so for Claude Code and Codex.
- **Plain terminals:** choose "Terminal" in place of a tool, and your own shell opens in the folder. An agent that you start there is on the board too, but Bellboard types no message and no answer in such a terminal. A file that you drop on the window while it is open, or paste into any terminal, is typed there as where it is: in quotes where the shell needs them, and without Enter.
- **The strip** above the terminal, in the panel beside the board, has every terminal of the window, each with its lamp. A button beside the name gives the terminal the whole window.
- **Idle terminals:** Settings, under Automation, lists the agents in the window that have been idle for 10 minutes or more: how much memory each holds, what it still runs, and a button to close it, or all of them with one yes. What an agent started and left behind ends with it. Bellboard never closes one by itself.
- **What a row says:** who the agent is, where it works, what its last step was and how full its context is. How long it has been open and when that step was are left out until you turn on the times in Settings, under Board. The last step and the context can be turned off there. A row that has stalled always says since when.
- **Settings** open in place of the board: the language, the notifications, what the board shows, which tools were found, the accounts, the automation, the phone, and all that Bellboard asks other programs or the internet for by itself.

| Shortcut | Mac | Windows |
|---|---|---|
| New agent or terminal | ⌘T or ⌘N | Ctrl+Shift+T or Ctrl+Shift+N |
| Next, previous terminal | ⇧⌘] and ⇧⌘[ | Ctrl+Shift+] and Ctrl+Shift+[ |
| Terminal 1 to 9 | ⌘1 to ⌘9 | Ctrl+Shift+1 to Ctrl+Shift+9 |
| Use the whole window | ⇧⌘↩ | Ctrl+Shift+Enter |
| Message box | ⌘L | Ctrl+Shift+L |
| Settings | ⌘, | Ctrl+, |

## Agents that start by themselves

Bellboard can start an agent by itself, only for a schedule that you made or an agent that you put in line. Each time is written down, with the reason, in Settings under Automation.

- **The line:** in Settings you can say how many agents may work at once, or that you want a warning while memory or the processor is nearly full. Both are off until you turn them on. While your limit is reached, or the warning is on and memory or the processor is nearly full, you are asked when you open a new agent in the window: wait in line, or start anyway. One that waits starts when there is room, and you can start or remove it yourself at any time. The line never pauses, slows or stops anything that runs. It is gone when you quit.
- **Schedules:** an agent that starts in a folder with a first message that you wrote, every day at a time, on chosen days of the week, or every few hours. A schedule is off until you have tried it once and switched it on. It runs only while Bellboard runs and the computer is awake; the window can be closed. A run that was missed is not started late, and one is skipped while the terminal of the last run is still open. While the computer is full, a run waits in line like any new agent.

What such an agent asks waits for you, as with any other. Nothing is installed in your system for this.

## Accounts and use

- **How much is used:** the icon's menu, Settings and the bar at the top of the window show the limits of your plans in Claude Code, Codex and Antigravity, as what you have used. A number in the bar that is older than 45 minutes is grey. A click on the bar opens Plan use: every limit of every account, also that of a single model, how much is left, how much of its time has passed, when it starts again, and whether the use lasts until then at this pace. It says how a limit runs only from a number that is fresh enough for that; one that was read long ago stands there with its age, and without a pace. In Settings, under Board, you can have only the accounts that have used more than 70 percent of a limit in the bar, or none. On a Mac you can have the limits beside the icon in the menu bar as well.
- **Several accounts:** for Claude Code and Codex you can add another account, for example to keep work and private apart. Each has a folder of its own, such as `~/.claude-work`, through the tool's own setting for it: [`CLAUDE_CONFIG_DIR`](https://code.claude.com/docs/en/authentication.md#log-in-with-multiple-accounts) or [`CODEX_HOME`](https://learn.chatgpt.com/docs/config-file/config-advanced). You sign in on the tool's own screen. Folders with such names that you have already are found. Somebody who is signed in to Claude Code in two of them is listed once.
- **Accounts of `cswap run`:** if you use [claude-swap](https://github.com/realiti4/claude-swap), its accounts and their agents are there by themselves. Bellboard asks about such an account only while you have it open, because the sign-in in its folder can be an old copy otherwise; at other times the last number stands there with its age. It does not offer them for new agents: open those with `cswap run`.
- **Changing accounts:** choose the account for new agents in the icon's menu or in the window, or for one agent when you open it. A Claude Code conversation can go on with another account, after you say yes, and stays with it. If you delete the folder of the account you chose, new agents get the usual one again.
- **An account for a folder:** in Settings you can say which account new agents use in a folder and in all below it. The dialog shows which account an agent gets, and from which rule, before you open it. An account that you pick there yourself comes before a rule, and a saved schedule keeps its own.
- **At a limit:** when the account of an agent is at its limit, a card under its terminal or conversation says so, and until when if that is known. That begins at 98 percent. Bellboard does not know whether you pay for more use than your plan has. If another account has room, you can go on with that one (Claude Code; it then gets the whole conversation, and you are asked first) or start a new agent with it (Codex, and Claude Code in the background). Or you wait. Nothing happens until you click.

Bellboard never reads, copies or moves a sign-in, and never changes accounts by itself. Several accounts are not a way around a maker's limits; the terms of each maker apply.

To know how much is used, Bellboard asks the tools themselves; for Claude Code that is its own `/usage`, which asks no model and uses nothing of your plan, and it needs Claude Code 2.1.317 or newer. An account is asked at most every 10 minutes while the window is open and one of its agents works, at most every 30 minutes when only one of these is so, and at most once an hour when neither is. These questions let your agents have the processor first.

## On your phone

Bellboard has no server, so it uses what the makers offer. You need nothing else on your computer.

- **Claude Code:** tick "Also use it from my phone" when you open an agent, or press "Continue on phone" on one that is idle. It then shows up in the Claude app under Code, where you can also answer its questions. Type `/remote-control` in its terminal for a QR code. This is Claude's own [Remote Control](https://code.claude.com/docs/en/remote-control); it needs a Claude subscription, not an API key.
- **Antigravity:** the same two buttons turn on its own [Remote Control](https://antigravity.google/docs/remote-control).
- **GitHub Copilot:** "Continue on phone" above its terminal types `/remote on`, and you press Enter: Bellboard cannot see whether Copilot is asking something at that moment. It is Copilot's own [remote control](https://docs.github.com/en/copilot/how-tos/copilot-cli/use-copilot-cli/steer-remotely), and has to be allowed once in Copilot, under `/environments`.
- **Codex:** the phone connection is set up in the [ChatGPT desktop app](https://learn.chatgpt.com/docs/remote-connections), not from here.

It is off until you turn it on, for each agent. A switch in Settings ticks the box for every new agent that you open in the window, and you can clear it each time. An agent that a schedule starts does not follow that switch: it is connected only when its own schedule says so. While it is on, the conversation goes through the maker's servers. Your computer has to stay on and awake.

## What it does and does not do

- **Only the makers' own programs.** Bellboard starts `claude`, `codex`, `agy` and the others exactly as you would, with your own account and settings. It never talks to a model itself. It adds to a command only the tool's own way to go on with a session, its own phone connection when you ask for it, and for Claude Code [a hook that does nothing and a status line](SECURITY.md#what-it-can-do), for that session only, so that its questions and limits can be shown. Claude Code runs both by itself; they ask nobody anything and change none of your settings. Your own status line still appears.
- **Nothing to set up.** It changes no tool's settings. It reads the records your tools already keep and the list of running programs.
- **Only on your computer.** No server, no Bellboard account, no tracking. It asks GitHub when it starts and once a day whether there is a new version. It asks the tools' own programs who is signed in and how much of your plan is used: every 10 to 60 minutes for each account, [by what goes on](#accounts-and-use), and sooner when you add an account, sign in or press "Look again". You can turn off both. Every 30 seconds, and every 2 minutes while the window is closed, it also runs `claude agents --json` for each Claude Code account but those of `cswap run`, to find agents that run in the background. That has no switch. So while the window is closed, it can take up to about 2 minutes until you hear that such an agent waits for you. [What it reads and writes](SECURITY.md#what-it-can-do).
- **It does not guess.** When it is not certain what a session is doing, the board says so.
- **It never answers for you.** There is no automatic approval, and there will not be.
- **It starts no agent that you have not set up.** It can start an agent by itself, only for a schedule that you made or an agent that you put in line, and each time is written down where you can read it.
- **It stays small.** It does not manage worktrees or show diffs. Other good tools do.

It follows the light or dark look of your system, in English and 繁體中文.

## What it costs to keep open

A window that is open all day has to cost little. The project has a limit for that, in percent of one processor core of an Apple-silicon laptop, while nothing happens: with the window in front 1.5 for the app, 1.5 for its page and 1 for drawing it, and with the window closed 1 for all of it. All numbers here are those of the app and its window, without the tools' own programs that it runs.

On one Mac, with the sample agents of this repository, it took 1.5 to 1.8 percent in all with the window in front, and about 250 MB of memory. With the window closed it took 1 percent. That is one computer, and no promise for yours. It takes more while agents write a lot, and a little more while it watches how full the computer is. On Windows nobody has measured it.

You can measure it yourself on a Mac, with the screen unlocked:

```sh
cargo build --release --locked -p bellboard
node tests/cost.mjs --check                 # the window in front, against the limits
node tests/cost.mjs --check --case hidden   # the start of the file has the other cases
```

## Tools

| Tool | State and current step | Subagents | Conversation | Context meter | Questions |
|---|---|---|---|---|---|
| Claude Code | yes | yes | yes | yes | yes, in Bellboard |
| Codex | yes | yes | yes | yes | approvals, in Bellboard |
| Antigravity (`agy`) | yes | | yes | | shown, answered in its terminal |
| Grok Build, Gemini CLI, GitHub Copilot, Cursor, Muse Code, OpenCode, Qwen Code, Amp, Droid, Kiro, Crush, Goose, Aider, and your own | that it is open and where; for how long too, with the times turned on | | | | in its terminal |

All of them can be opened, used and stopped in Bellboard. Good to know:

- **Your own agent:** add it in Settings, under Agents, with a name and the command that you type for it. It needs no code. It shows as waiting for you when it rings the terminal bell or reports its state in a terminal of Bellboard.
- **Sign in:** Settings has a button for each tool whose maker, or whose own help, says how. It runs the tool's own command, such as `codex login`, in a terminal in the window. What you type there goes to that tool only. An account of `cswap run` has no such button, because claude-swap renews that sign-in itself.
- **The Codex app:** on a Mac, the conversations that OpenAI's desktop app has open are on the board while they work, and for an hour after their last word. You can read them here; answer and stop them in that app. What the board says about them can be ten seconds old. One that works counts for your limit of agents like any other. On Windows nothing says which ones are open, so they are not shown.
- Codex, Antigravity and others report in their terminal that they wait for you, through an open standard ([OSC 7501](https://www.superlogical.com/rex/docs/build/program-status)). Bellboard hears that, or a plain terminal bell, from agents that run inside it. They do not write it down, so for a Codex or Antigravity session in another terminal the board shows "working" at that moment.
- For a Claude Code session outside Bellboard the board always shows that it waits for you. What it asks can be shown only when your Claude Code has a `PreToolUse` hook, because otherwise it writes the question down after the answer.
- Notifications come only while you are not looking at the window. Your system asks once whether it may show them. You can turn them off, or also get one when an agent is done. If none comes on a Mac, look in System Settings under Notifications: while Bellboard is off there, macOS shows none, and Bellboard does not tell you so.
- On a Mac, the first agent in a folder under Desktop makes macOS ask whether Bellboard may use that folder. Its terminal stays empty until you answer.
- The message box is for messages. Type a tool's own commands, such as `/clear`, in its terminal. A text that begins with a slash usually stays on the input line, because the tool opens a list there and Enter could choose something in it. While a tool shows a numbered choice, answer that in the terminal first.
- The message box knows the input lines of Claude Code, Codex and Antigravity. If it finds none, it types nothing and says so. In a tool that does not report what it is doing, that is also so when it is not certain of the line. A status line of your own that begins with a mark such as `❯` closes the message box too, because it looks like an input line.
- A message of several lines can be refused: a tool takes one only when it has switched on pasting in brackets. Whether Windows passes that switch on is not known.
- A first message that Bellboard types for you is sent only once the tool is ready for it. If that does not work, the text stays on the input line or in the message box, and the window says why. A folder that the tool does not trust yet asks its own question first, and only you answer it.
- Memory counts as nearly full on a Mac when macOS itself says that memory is under pressure, and on Windows from 90 percent. For the processor it is 85 percent. When Windows fails to count, that reads as a full processor.
- When the clocks go forward in spring, a daily schedule at a time in the hour that is left out does not run that night.
- Before 0.4.0 was published, it was tried in the real window on a Mac with the real Claude Code: opening, messages, questions, the conversations from before, the line, schedules, an account for a folder, and closing and opening again. Codex, Antigravity and Cursor were only started there.
- First messages and schedules have been tried with the real Claude Code, and not yet with Codex or Antigravity. Also never tried: the line while memory is really short, and the card for an account at its limit, with one that really is. The card goes by the numbers that the tools give. The screens of Claude Code in the tests are those of version 2.1.358.
- What 0.4.1 added, the choices under Board and the buttons of the empty board, is tested in the page, in Chrome. Nobody had used it in the real window before it was published.
- What 0.4.2 added is tested in the page, in Chrome: the conversation with its tables and code, the files on a message and in a terminal, and Plan use. Of these, only Plan use has been opened in the real window, on a Mac, after it was published. Nobody has pasted or dropped a file in the real window, on either system. The real Claude Code 2.1.358 showed `[attached: …]` on its input line as it was typed, and it was not sent there; Codex and Antigravity have not been tried with it.
- What 0.4.4 added was opened in the real window on a Mac before it was published, with the real Claude Code 2.1.358: the use of the usual account and of one of `cswap run` was the same as `cswap list` said, and the agents of both were on the board. On Windows nobody has tried whether Claude Code answers Bellboard how much is used, and nobody has looked for `cswap run` there.
- What 0.4.5 changed was tried in the real window on a Mac before it was published: open, closed, and opened again.
- Of what 0.4.6 added, the conversations of the Codex app were looked at in the real window on a Mac before it was published, with the real app. An agent of your own, the button to sign in, the phone command of Copilot and Muse Code are tested with stand-ins only: nobody has tried them with a real program yet.
- What 0.4.7 added was tried in the real window on a Mac before it was published, with the real Claude Code 2.1.358: a message to an agent in another terminal, once with Cancel and once with "Move and send". The agent was idle and the message had no files. Codex, Antigravity, an agent in the background, files for an agent elsewhere, and Windows are tested with stand-ins only, or in the page.
- What 0.4.8 changed, the moment in which a first message is typed, is tested with stand-ins only. Its window and a terminal in it were opened on a Mac before it was published.
- Of 0.4.9, the terminal that the graphics processor draws was tried in the real window on a Mac before it was published, with stand-ins that write as agents do, and its drawing was measured in the Mac's WebKit. Nobody has looked at it on Windows yet, where it was only tested in Chrome. The filter, the + beside a folder, a subagent beside its terminal and closing all idle agents at once were tested in the page in Chrome. That what an agent left behind ends with it was tested with stand-ins, on both systems.
- "Update" has been tried twice with a real update, on a Mac: a 0.4.1 that was installed found 0.4.2, and that one 0.4.3, and one click downloaded it, put it in place and opened it again. No agent ran in its window then, so the question that comes first in that case was not part of it. On Windows nobody has tried it. If it does not work for you, download the new version above, and please [tell us](../../issues/new/choose).
- The tools in the last row were added by the name of their command, and most have not been tried with the real program yet. If one does not show up, please [tell us](../../issues/new/choose).
- Agents that run inside Bellboard go on when you close its window, and end when you quit it. It asks first.
- The Mac version is built and tested on macOS 26. It asks for 13.3 because the terminal in its window needs the WebKit that came with that version. It has not been tried on 13.3, or on any other macOS older than 26.
- The Windows version is tested by GitHub on a real Windows machine at every change, except for nearly all tests of the app's own commands: opening, typing, the line and the schedules are tested on the Mac only. Nobody has used it by hand with a real agent yet. That is so for the shortcuts, the line, the schedules and the accounts by folder too.
- On Windows a program cannot be asked to end from outside, so Stop ends it at once. The conversation up to that point is kept.

## How it is built

- Much of the code is written with coding agents.
- Every change is tested on a real Mac and a real Windows machine at GitHub. The tests click and type in the page in Chrome on both, and open the built app on both. Most tests of the app's own commands run on the Mac only.
- What the page shows of a session never becomes HTML. It goes in as plain text.

<!-- For the owner, in their own words: what they check themselves before a change goes in. -->

## Development

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org).

```sh
npx @tauri-apps/cli@2 build           # the app and its installer
cargo run -p bellboard                # the app, to try a change
cargo test -p bellboard-core          # the core
node tests/app.mjs                    # the app's commands, many tests at once
node --test tests/web/*.test.js       # the page
node tests/page.mjs                   # the page in Chrome: clicks and keys reach the right agent (BELLBOARD_AT_ONCE=4: four scenes at once)
node tests/demo-home.mjs              # a folder of fake sessions; the file explains how to use it
node tests/cost.mjs                   # what the window costs to keep open (Mac; needs a release build)
```

- `core/` finds and reads the agents. No window code.
- `app/` is the window, the terminals in it, and the commands the page may call.
- `web/` is the page: plain HTML, CSS and JavaScript, no build step.

Written in Rust with [Tauri](https://tauri.app); the terminal is [xterm.js](https://xtermjs.org). To add a tool, add one line to `core/src/tools.rs`. More in [CONTRIBUTING.md](CONTRIBUTING.md). The code standard and the format of tests, for coding agents and for people, are in [AGENTS.md](AGENTS.md).

## 繁體中文

在一個視窗看到電腦上所有 coding agent：誰在工作、誰在等待你、誰已完成。可以直接回答、開啟或停止。

![Bellboard 示範：篩選、閱讀對話、開新 agent、一按回答問題、拒絕指令、移走已停滯的 session](media/demo-zh.gif)

**安裝**：[macOS 版](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-macOS.dmg)已簽名並經 Apple 檢查，需要 macOS 13.3 或更新的版本。[Windows 版](https://github.com/ChiFungHillmanChan/bellboard/releases/latest/download/Bellboard-Windows-Setup.exe)尚未簽名，第一次開啟時請選「其他資訊」，再選「仍要執行」。有新版本時，「設定」按鈕會有標記，設定和圖示的選單會出現「更新」，按一下便會安裝；如果視窗內有 agent 在執行，會先問你。（0.4 之前的版本未有這個功能，請再下載一次。）

**使用方法**

1. 開啟 Bellboard。在任何 Terminal 執行中的 agent 會自動出現。看板空白時，會為每個在你電腦上找到的工具顯示一個按鈕。
2. 看燈號：綠色是執行中，橙色是等待你，紅色是已停滯。點選上方的數字可以篩選；工具旁邊的「篩選」還可以按帳戶和執行位置篩選。
3. 點選一個 agent，閱讀它的對話、跳到它的視窗，或把它移到 Bellboard 內繼續。
4. 按「開新 Agent」，選擇工具和資料夾，便會在視窗內的真正 Terminal 開啟。Claude Code、Codex 和 Antigravity 可以同時寫下第一則訊息。看板上每個資料夾旁邊的小「＋」會直接選好那個資料夾。
5. 有 agent 等待你時，會在最上方彈出，等得最久的排最先。在 Bellboard 內執行的 Claude Code 和 Codex，按一下便可回答或批准。
6. 可以關閉視窗讓 agent 繼續執行。Bellboard 會留在選單列（Windows 是通知區域），顯示有多少個 agent 等你，並在需要你時發出通知。回來時會列出你離開期間完成了甚麼。如果結束 Bellboard，在它裏面的 agent 會一併結束；它會先問你。
7. 「以前的對話」列出 Claude Code、Codex 和 Antigravity 的舊對話，可以搜尋、閱讀和繼續。
8. 可以停止不需要的 agent，或移走早已停滯的 session。對話會由工具保留。

**在視窗內工作**

- 訊息欄：在 agent 的 Terminal 下面寫訊息給它，按 Enter 傳送，按 Shift+Enter 換行。Bellboard 會把文字輸入到工具自己的輸入列，看到那裏只有你的文字才會按 Enter。看到工具正在提問時，它不會輸入任何內容；如果工具不會報告自己的狀態，便只會在能夠確定輸入列的位置時才輸入。工具自己的指令（例如 `/clear`）請直接在 Terminal 輸入。
- 在其他 Terminal 執行的 agent：Claude Code、Codex 或 Antigravity 在別處執行時，也可以在同一個訊息欄寫訊息和附加檔案。按「傳送」後會先問你：確認後，它會在原來的視窗結束，同一個對話會在 Bellboard 接續，等 agent 準備好便送出你的訊息。正在進行的步驟會中斷。按「取消」的話，文字會留在訊息欄。如果想 agent 留在原處，請按「顯示 Terminal 視窗」，在那裏輸入。
- 給 agent 的檔案：把螢幕截圖，或你複製了的檔案和資料夾，貼到訊息欄，或拖入視窗。每一項都會成為訊息欄上面的一張卡，按一下可以放大查看。Agent 會在你的文字後面收到它們的位置，寫成 `[attached: …]`。檔案會留在原處；貼上而又不是檔案的內容，會在 Bellboard 自己的資料夾保留七日。
- 對話：agent 寫的內容會有它的標題、清單、表格、引文和程式碼。程式碼有複製按鈕，太闊的表格可以自行左右移動。Agent 一言不發地做了很多步時，只顯示最後三步，另有按鈕顯示之前的。連結會連同網址顯示，不能點選。
- Subagent：Terminal 上面有一行，顯示這個 agent 有多少個 subagent、多少個正在執行。按一下便會列出它們，再點選一個，它的對話便會在 Terminal 旁邊開啟（Claude Code 和 Codex）；Terminal 會繼續執行，按「✕」可以收起對話。視窗太窄時，對話會在 Terminal 前面。
- 自己的 Terminal：選擇「Terminal」而不是工具，便會在資料夾開啟你平時的 shell。你在裏面開的 agent 也會在看板出現，但 Bellboard 不會在這種 Terminal 輸入訊息或答案。開着它時拖入視窗的檔案，或貼到任何 Terminal 的檔案，會以它的位置輸入到那裏：shell 需要時會加上引號，不會按 Enter。
- 分頁：在看板旁邊的面板內，Terminal 上面有一列分頁，顯示這個視窗的所有 Terminal 和它們的燈號。名稱旁邊的按鈕可以讓 Terminal 使用整個視窗。
- 閒置的 Terminal：在設定的「自動化」會列出視窗內閒置了 10 分鐘或以上的 agent、佔用多少記憶體、仍在執行甚麼，並有關閉按鈕，也可以一次全部關閉。Agent 啟動後留下的程式會一併結束。Bellboard 不會自行關閉它們。
- 每一行顯示甚麼：這個 agent 是誰、在哪個資料夾工作、最近一步做了甚麼，以及上下文用了多少。開啟了多久和那一步在何時，要在設定的「看板」開啟「時間」才會顯示；最近一步和上下文用量也可以在那裏關閉。已停滯的 agent 一定會顯示由何時開始。
- 設定會在看板的位置開啟，包括語言、通知、看板顯示甚麼、找到了哪些工具、帳戶、自動化、手機，以及 Bellboard 自行向其他程式或互聯網查詢的所有項目。鍵盤快速鍵也列在那裏，例如 ⌘T（Windows：Ctrl+Shift+T）開新 agent 或 Terminal，⌘L（Ctrl+Shift+L）前往訊息欄。

**自行開啟的 agent**：Bellboard 可以自行開啟 agent，但只限於你設定的排程，或你放入輪候的 agent。每一次都會連同原因寫在設定的「自動化」，你可以隨時查看。

- 輪候：在設定可以選擇最多同時有多少個 agent 執行，或在記憶體或處理器快要用盡時先提醒你。兩項預設都是關閉的。執行中的 agent 已達你的上限時，或你開啟了提醒而記憶體或處理器快要用盡時，你在視窗內開新 agent 會先問你加入輪候還是仍要開啟。輪候中的 agent 會在有空位時開啟，你也可以隨時立即開啟或移走它。輪候功能絕不會暫停、減慢或停止任何正在執行的程式。結束 Bellboard 後，輪候名單便會消失。
- 排程：在你選擇的資料夾開啟 agent，並送出你寫好的第一則訊息；可以每日、在一星期的某幾日，或每隔幾小時執行。你要先試一次，再把它開啟，排程才會生效。它只會在 Bellboard 執行中而電腦沒有睡眠時執行，視窗可以關閉。錯過了的執行不會補做；上一次的 Terminal 仍未關閉時，會略過這一次。電腦繁忙時，它會像其他新 agent 一樣輪候。

這些 agent 有問題時，會像其他 agent 一樣等待你。Bellboard 不會為此在系統安裝任何東西。

**帳戶與用量**：圖示的選單、設定和視窗頂部會顯示 Claude Code、Codex 和 Antigravity 的計劃已用了多少。視窗頂部超過 45 分鐘前讀取的數字會變成灰色。按一下視窗頂部的用量，便會開啟「計劃用量」：每個帳戶的每一項限額（包括個別模型的限額）、剩餘多少、它的時間過了多少、何時重設，以及按現時的速度能否用到那時。讀數夠新才會說速度；很久以前讀取的數字只會連同它的時間顯示，不會說速度。在設定的「看板」可以改為只顯示用了某項限額超過 70% 的帳戶，或全部不顯示。在 Mac 亦可以把用量直接顯示在選單列。Claude Code 和 Codex 可以加入多個帳戶，例如把工作和私人分開：每個帳戶有自己的資料夾（例如 `~/.claude-work`），使用的是工具官方的設定，登入只在工具自己的畫面進行。在設定的「Agent」可以按「登入」，它會在視窗內的 Terminal 執行工具自己的登入指令，例如 `codex login`；你輸入的內容只會交給那個工具。`cswap run` 的帳戶沒有這個按鈕，因為 claude-swap 會自行更新它的登入。同一個人在兩個資料夾登入了 Claude Code，只會列出一次。如果你使用 `cswap run`，它的帳戶和 agent 會自動出現；Bellboard 只在你開着該帳戶時查詢它的用量，其他時間會顯示上次的數字和時間，也不會用它開新 agent，請繼續用 `cswap run` 開啟。你可以選擇新 agent 使用哪個帳戶，Claude Code 的對話也可以在你確認後用另一個帳戶繼續。在設定可以為資料夾選擇帳戶：在那個資料夾和它下面的所有資料夾，新 agent 會使用該帳戶；開啟前會顯示使用哪個帳戶和來自哪條規則。你親自選擇的帳戶優先於規則，已儲存的排程會保留自己的帳戶。Agent 的帳戶達到用量上限時（由 98% 起計），它的 Terminal 或對話下面會出現一張卡，如果知道何時重設，也會一併顯示。Bellboard 不知道你有沒有付費使用計劃以外的用量。如果另一個帳戶仍未達到上限，你可以用它繼續（Claude Code；那個帳戶會得到整個對話，並會先問你）或用它開新 agent（Codex，以及在背景執行的 Claude Code），也可以等待。你沒有按下按鈕，便甚麼也不會發生。Bellboard 不會讀取或搬動登入資料，也不會自行轉換帳戶。多個帳戶不是用來繞過限額的，請遵守各公司的條款。Claude Code 的用量來自它自己的 `/usage`，不會使用模型，也不計入你的用量，需要 Claude Code 2.1.317 或更新的版本。視窗開着而帳戶的 agent 有工作時，每個帳戶最多每 10 分鐘查詢一次；只符合其中一項時，最多每 30 分鐘一次；兩項都不符合時，最多每小時一次。查詢時會讓你的 agent 優先使用處理器。

**自己的 agent 和 Codex app**：在設定的「Agent」可以加入自己的 agent，只需填寫名稱和你平時輸入的指令，不用寫程式碼；它要在 Bellboard 的 Terminal 裏響鈴或回報狀態，才會顯示「等待你」。在 Mac 上，OpenAI 桌面程式開着的 Codex 對話在執行時，以及最後一句之後一小時內，會在看板出現。你可以在這裏閱讀，但要在那個程式內回答和停止；看板上關於它們的資料最多會遲約 10 秒；執行中的對話會像其他 agent 一樣計入你設定的上限。Windows 沒有資料說明哪些對話開着，所以不會顯示。

**用手機操作**：Bellboard 沒有伺服器，所以使用各工具官方的手機連線。開新 agent 時剔選「同時可以用手機操作」，或在閒置的 agent 按「用手機繼續」，然後在手機的 Claude app 開啟 Code 分頁。在它的 Terminal 輸入 `/remote-control` 可以看到 QR code。Antigravity 的做法一樣。GitHub Copilot 也可以按「用手機繼續」：Bellboard 會在它的 Terminal 輸入 `/remote on`，由你自己按 Enter，因為 Bellboard 看不到 Copilot 當時是否正在提問；第一次使用前，要在 Copilot 的 `/environments` 允許。Codex 要在 ChatGPT 桌面程式內設定。預設是關閉的。在設定可以讓每個在視窗內開啟的新 agent 都預先剔選，每次都可以取消；由排程開啟的 agent 不會跟隨這個設定，只看排程自己的選擇。開啟期間，對話內容會經過該公司的伺服器，電腦亦要保持開啟。

Bellboard 只會執行各工具原本的程式，使用你自己的帳戶，不會更改它們的設定。在 Bellboard 內開啟的 Claude Code session 會多了一個甚麼也不做的 hook 和一個狀態列程式（只限那個 session），讓 Bellboard 知道它的問題和用量；它們由 Claude Code 執行，不會向你提問，也不會更改你的設定，你自己的狀態列仍會顯示。Bellboard 只在你的電腦上讀取資料，不會傳送你的任何資料，也不會代你批准任何要求。它在開啟時和每日向 GitHub 查詢一次有沒有新版本，並請各工具自己的程式查詢誰已登入和用量：每個帳戶每 10 至 60 分鐘一次，加入帳戶、登入或按「重新查詢」時會提早。這兩項都可以在設定關閉。另外，它每 30 秒（視窗關上時每 2 分鐘）會為每個 Claude Code 帳戶（`cswap run` 的除外）執行一次 `claude agents --json`，用來找出在背景執行的 agent；這一項沒有開關。所以視窗關上時，在背景執行的 agent 等待你，最多約 2 分鐘後才會通知你。

**保持開啟的資源用量**：這個項目為自己定下上限，以 Apple 晶片手提電腦的一個處理器核心計算，沒有事情發生時，視窗在最前面的話，程式佔 1.5%、頁面佔 1.5%、繪圖佔 1%；視窗關閉後，全部合計 1%。這裏的數字只計算 Bellboard 和它的視窗，不包括它執行的各工具程式。在一部 Mac 上用本 repo 的示範 agent 量度，視窗在最前面時合計為 1.5% 至 1.8%，記憶體約 250 MB；視窗關閉後為 1%。這只是一部電腦的結果，不保證你的電腦也一樣。Agent 輸出大量文字時會用得較多。Windows 上從未量度過。在 Mac 上可以用 `node tests/cost.mjs` 自行量度，方法見上面的英文部分。

**要留意的**

- 在其他 Terminal 執行的 Codex 或 Antigravity 等待你時，看板仍會顯示「執行中」，因為它們只會在自己的 Terminal 報告，不會寫下來。在 Bellboard 內執行的便會顯示正在等你。
- 在 Bellboard 以外執行的 Claude Code 等待你時，看板一定會顯示；但只有在你的 Claude Code 設有 `PreToolUse` hook 時，才能顯示它問甚麼。
- 在 Windows 上，未有人試過 Claude Code 會不會回答 Bellboard 的用量查詢，也未有人試過 `cswap run` 的帳戶。
- 訊息欄認得 Claude Code、Codex 和 Antigravity 的輸入列。找不到輸入列，或工具不會報告自己的狀態而又不能確定時，便不會輸入，並會告訴你。如果你自己的狀態列以 `❯` 之類的符號開頭，看來會像輸入列，訊息欄也會因此關閉。
- 多行的訊息有可能被拒絕：工具要開啟了「bracketed paste」才能接收。Windows 會不會傳遞這個開關，目前並不清楚。
- 記憶體「快要用盡」的意思：在 Mac 是 macOS 自己表示記憶體有壓力，在 Windows 是用了 90% 或以上。處理器是 85% 或以上。Windows 未能計算時，會當作處理器已滿。
- 春季調快時鐘的那一晚，如果每日排程的時間正好在被跳過的一小時內，當晚便不會執行。
- 上面英文列表最後一行的工具，只是按指令名稱加入，大部分未用真正的程式試過。
- 在 Mac 上如果收不到通知，請到「系統設定」的「通知」查看：Bellboard 在那裏被關閉的話，macOS 不會顯示任何通知，而 Bellboard 不會告訴你。
- 在 Mac 上第一次在「桌面」下面的資料夾開啟 agent 時，macOS 會問是否讓 Bellboard 使用該資料夾。你回答之前，它的 Terminal 會是空白的。
- 在 Windows 不能從外面請程式自行結束，所以「停止」會即時結束它。之前的對話會保留。

**試過和未試過的**：0.4.0 推出前，曾在 Mac 的真正視窗內用真正的 Claude Code 試過：開啟、訊息、提問、以前的對話、輪候、排程、按資料夾使用帳戶，以及關閉後再開啟；Codex、Antigravity 和 Cursor 只開啟過。0.4.1 新增的「看板」選項和空白看板的按鈕，只在 Chrome 內的頁面測試過；推出前未有人在真正的視窗內用過。0.4.2 新增的功能，即有表格和程式碼的對話、訊息和 Terminal 的檔案，以及「計劃用量」，都在 Chrome 內的頁面測試過；當中只有「計劃用量」在推出後曾在 Mac 的真正視窗內開啟過。未有人在真正的視窗內貼上或拖入過檔案，兩個系統都沒有。真正的 Claude Code 2.1.358 會把 `[attached: …]` 原樣顯示在輸入列，當時沒有把它送出；Codex 和 Antigravity 未試過。0.4.5 的改動在推出前曾在 Mac 的真正視窗內試過：開着、關上，以及再開啟。0.4.6 新增的功能之中，Codex app 的對話在推出前曾在 Mac 的真正視窗內配合真正的程式看過；自己加入的 agent、「登入」按鈕、Copilot 的手機指令和 Muse Code 只用替身程式測試過，未有人用真正的程式試過。0.4.7 新增的功能，在推出前曾在 Mac 的真正視窗內用真正的 Claude Code 2.1.358 試過：傳送訊息給在其他 Terminal 執行的 agent，一次按「取消」，一次按「移動並傳送」；當時 agent 閒置，訊息沒有附加檔案。Codex、Antigravity、在背景執行的 agent、給別處 agent 的檔案，以及 Windows，只用替身程式或在 Chrome 內的頁面測試過。0.4.8 改變了輸入第一則訊息的時機，這部分只用替身程式測試過；推出前曾在 Mac 上開啟它的視窗和其中一個 Terminal。0.4.9 改由圖像處理器繪畫 Terminal：推出前曾在 Mac 的真正視窗內，配合像 agent 般輸出文字的替身程式試過，繪畫速度則在 Mac 的 WebKit 量度過；在 Windows 只在 Chrome 測試過，未有人親眼看過。「篩選」、資料夾旁邊的「＋」、在 Terminal 旁邊開啟 subagent，以及一次關閉所有閒置的 agent，都只在 Chrome 內的頁面測試過。結束 agent 留下的程式，在兩個系統都用替身程式測試過。「更新」曾在 Mac 上用真正的新版本試過兩次：已安裝的 0.4.1 找到 0.4.2，它之後又找到 0.4.3，按一下便下載、換上並重新開啟。當時視窗內沒有 agent 在執行，所以沒有經過那種情況下會先出現的提問。Windows 上未有人試過。如果更新不成功，請在上面再下載一次，並告訴我們。第一則訊息和排程只曾用真正的 Claude Code 試過，未用 Codex 或 Antigravity 試過。從未試過的還有：記憶體真正不足時的輪候，以及帳戶真正達到用量上限時的那張卡；那張卡是根據各工具提供的數字顯示的。測試所用的 Claude Code 畫面來自 2.1.358 版。Mac 版在 macOS 26 上建置和測試；要求 13.3，是因為視窗內的 Terminal 需要隨該版本推出的 WebKit，但未曾在 13.3 或其他比 26 舊的 macOS 上試過。Windows 版每次修改都會在 GitHub 的真正 Windows 電腦上測試，但程式自己的指令（開啟、輸入、輪候和排程）幾乎只在 Mac 上測試。亦未有人用真正的 agent 親手試過 Windows 版，包括快速鍵、輪候、排程和按資料夾使用帳戶。

**製作方式**：有很多程式碼是用 coding agent 寫成的。每次修改都會在 GitHub 的真正 Mac 和真正 Windows 電腦上測試。頁面顯示的 session 內容絕不會變成 HTML，只會當作純文字。

<!-- 留給作者用自己的話寫：每次修改前，自己會檢查甚麼。 -->

Bellboard 是獨立製作的軟件，與 Anthropic、OpenAI、Google 和 xAI 無關。

## Licence

[MIT](LICENSE). The libraries inside keep their own licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Bellboard is an independent project, not connected with Anthropic, OpenAI, Google or xAI. Claude Code, Codex, Antigravity and the other names belong to their makers, who have no part in it.
