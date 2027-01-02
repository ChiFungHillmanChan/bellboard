# Changelog

## 0.4.9

- Typing does not wait any more while an agent draws its screen. The page drew each letter as text of its own, which could hold it up for a tenth of a second and more at a time. Now the graphics processor draws the terminal that is on the screen. Where the computer has none that can, all is drawn as before.
- A subagent opens beside the terminal of its agent, and not in its place. The terminal goes on, and you can type in it meanwhile. ✕, or another click on the subagent, closes it. In a narrow window there is no room for both, and it is in front until you close it.
- Filter the board: a button beside the tools shows only what works, waits, is idle or has stalled, only some of your accounts, or only what runs in Bellboard, in another terminal or in the background. Each choice says how many there are.
- A small + beside each folder on the board opens a new agent or a terminal there.
- What you close is gone. When you close an agent in the window, the programs that it had started and left behind end with it. Before, such a program could go on with nobody to see it. What you started yourself in a plain terminal goes on, as in every terminal.
- Settings, under Automation, has a button that closes all idle agents of the window with one yes.

## 0.4.8

- The first message of a new agent is not typed while the tool still draws its screen. Before, Bellboard could type it in the very moment in which the tool closed a list of its own, such as its question about an update. Then it had to take the text back and type it again, or left it on the input line for you to send.

## 0.4.7

- Write to an agent that runs in another terminal. Before, its message box looked open, and nobody could click it, type in it, or paste or drop a file there. Now all of that works, and each agent keeps its own draft. Send asks you first: then the agent is ended in its own window, the same conversation goes on in Bellboard, and your message is sent there once the agent is ready for it. A step in progress is cut off, as with "Move here". After Cancel, or when the agent cannot be moved, your words and files are still in the box. A message that is too long is refused before anything is ended.
- While such an agent asks something, you can write the next message, and send it once the question is answered.
- An agent of Claude Code in the background gets your message as it is opened here, without a question, as nothing ends for it. It need not be idle for that.
- What you had typed to an agent comes along when you move it here with the button. If the agent ends before that, the words stay where you can copy them.
- A conversation of the Codex app has no message box any more, only the words that say why: you answer it in that app.

## 0.4.6

- On a Mac, the conversations that OpenAI's desktop app has open are on the board, with the label Codex app: while they work, and for an hour after their last word. You can read them here. You answer and stop them in that app. What the board says about them can be ten seconds old: that keeps Bellboard cheap to have open. On Windows nothing says which ones are open, so they are not shown there.
- Add an agent of your own in Settings, under Agents: a name and the command that you type for it. It needs no code. It is found, opened and stopped like every other tool that Bellboard does not read, and it shows as waiting for you when it rings the terminal bell or reports its state in a terminal of Bellboard.
- Sign in to a tool from Settings. The button runs the tool's own command for that, such as `codex login`, in a terminal in the window. What you type there goes to that tool only. There is a button only for a tool whose maker, or whose own help, says what the command is, and none for an account of `cswap run`.
- "Continue on phone" for GitHub Copilot types `/remote on`, and you press Enter: Bellboard cannot see whether Copilot is asking something at that moment.
- Muse Code is one of the tools, found by the name of its command.

## 0.4.5

- Less runs while the window is closed. To find the agents that run in the background, Bellboard starts `claude agents --json` for each account of Claude Code but those of `cswap run`. It did so every 30 seconds, and now it does so every two minutes while the window is closed. With the window open it is every 30 seconds as before, and when you open the window it looks at once. So while the window is closed, Bellboard can take up to about two minutes to notice that an agent in the background waits for you.

## 0.4.4

- The use of Claude Code is the one of now. Before, Bellboard knew it only from sessions that were opened in its own window, so it could stand still for days while you worked in another terminal. Now it asks Claude Code itself, with its `/usage`. That asks no model and uses nothing of your plan. The limit of a single model, such as Fable, is shown too, and a number is still known after Bellboard was closed.
- The accounts of `cswap run` are there by themselves, with their use and their agents; you add nothing. Bellboard asks about such an account only while you have it open, and otherwise shows the last number with its age. It offers none of them for a new agent: open those with `cswap run`, as before.
- Somebody who is signed in to Claude Code in two folders is listed once.
- Every percentage says that it is what you have used, also in the icon's menu, and Plan use says how much is left as well: Codex shows what is left on its own screen, so the same limit looked like two. A number in the bar that is older than 45 minutes is grey, and says its age when you point at it.
- Asking costs less. An account is asked at most every 10 minutes while the window is open and one of its agents works, at most every 30 minutes when only one of these is so, and at most once an hour when neither is. Codex and Antigravity were asked every five minutes before, whatever happened. All these questions let your agents have the processor first.

## 0.4.3

- Plan use says how a limit runs only from a reading that is fresh enough for that. A number that was read days ago still stands there with its age, and no longer with a time by which the limit would be used up: what was used since then, nobody knows. A reading carries a pace while more of the time that has passed lies before it than after it.

## 0.4.2

- The conversation of an agent reads like a conversation. What the agent wrote has its headings, lists, tables, quotes and code as they were meant, and none of the marks that they were written with. A block of code has a button that copies it. A table that is too wide moves by itself. Your own words stand on the right. Of many steps that an agent took without a word, the last three are in sight, and a button shows the ones before. A link is shown with its address and cannot be clicked: Bellboard still opens nothing on the internet.
- Attach files to a message. Paste a picture of the screen, or files and folders that you copied in the Finder or the Explorer, into the message box of an agent, or drop them on the window. Each stands on a small card above the box, and a click shows it larger: a picture as it is, the names in a folder, and of every other file its name, its size and where it is. The agent gets the paths after your words, as `[attached: …]`. A file stays where it is. Only what was pasted and is no file is kept, in Bellboard's own folder, for seven days. See [SECURITY.md](SECURITY.md) for what Bellboard reads of an attached file.
- A terminal takes files too. A file that you drop on the window while a plain terminal is open, or paste into any terminal, is typed there as where it is: in quotes where the shell needs them, with a space after it, and without Enter. Before, a paste typed only the name of the file, and a drop on a plain terminal went nowhere.
- See how each plan runs. A click on the use at the top of the window opens Plan use: every limit of every account with its number and its bar, a line across the bar for how much of the limit's time has passed, when it resets, and whether the use lasts until then at this pace. Look again asks the tools at once, and Manage accounts leads to Settings.
- The bar at the top shows the use of every account again, the fullest first. Under Settings, Board you can still have only those near a limit there, or none: then a word, Use, stands in their place and opens the same view. 0.4.1 wrote "near a limit" into its settings by itself, so that is read as no choice; who chose always or never keeps that.
- In a narrow window the parts of Settings stand in rows, all in sight. One line that slid sideways had the system's scroll bar over it, and its last part was cut off.

## 0.4.1

- A calmer window. The bar at the top shows the use of an account only once it is near a limit (more than 70 percent of one), a row of the board no longer says how long its agent has been open or when its last step was, and it has no line for an agent that has said nothing. Settings has a new part, Board, where you choose all of this yourself: the use in the bar always, near a limit or never, and the last step, the times and the context each on or off. The use of every account is still under Accounts and use, as before.
- The empty board has a button for each tool that was found on this computer, and one click opens the dialog with that tool chosen. Where no tool was found it says so, and leads to the list of the tools that Bellboard knows.
- The dialog for a new agent no longer lists the tools that are not installed: they are in Settings, under Agents. The folder that Bellboard reads for Claude Code is in Settings too now, under About.
- Newer libraries inside: Tauri 2.13 for the window, its updater 2.14, and the newest of the others that fit together. This takes in the fixes for the faults that were known in seven of them (`zip`, `tar`, `cookie`, `serde_with`, `tauri`, `rand`, `glib`).

## 0.4.0

This version also brings everything of 0.3.0, which was never published. If you have 0.1 or 0.2, please download this version once by hand. After that an "Update" button in Settings and in the icon's menu does it: it asks first when agents run in the window, and it installs only a file with the right signature.

**Work in the window**

- A message box under each agent's terminal. Bellboard types your text on the tool's own input line and presses Enter only when it sees the text alone there, also when it is a long one of many rows. A new agent of Claude Code, Codex or Antigravity can get a first message in the same way.
- The subagents of Claude Code and Codex stand above the terminal, and a click shows the conversation of one.
- Plain terminals with your own shell, a strip with every terminal of the window, and a button that gives a terminal the whole window.
- Keyboard shortcuts for the terminals, the message box and Settings, where they are listed. On Windows, Ctrl+N alone no longer opens the dialog for a new agent: it is Ctrl+Shift+T or Ctrl+Shift+N now.
- Settings open in place of the board, in seven parts: general, agents, accounts, automation, phone, what Bellboard may call, about. The bar at the top has less in it.
- The dialog for a new agent says on its button which tool it opens. In a low window it leaves out the tools that are not installed.
- With a contrast theme of Windows you see which switch is on, which filter, setting and row of the board is chosen, and the colour of each lamp. The counts at the top have a name also in a narrow window, where there is no room for the word.

**Agents that start by themselves, if you want that**

- The line: say how many agents may work at once, or ask for a warning while memory or the processor is nearly full. A new agent then waits in line or starts anyway, as you choose. Both are off until you turn them on.
- Schedules: start an agent with your own first message every day, on chosen days of the week, or every few hours. A schedule is off until you have tried it once and switched it on. It runs only while Bellboard runs and the computer is awake, and a missed run is not started late.
- When a run did not happen, you get a notification while you are not looking at the window, and Settings says why, also when Bellboard was not open at that time.
- Settings, under Automation, says what Bellboard did by itself, and why.
- It still never answers a question for you, and never changes accounts by itself.

**Your accounts and how much is used**

- The icon's menu and the window show the limits of your plans in Claude Code, Codex and Antigravity, and the window also says when they start again.
- Several accounts for Claude Code and Codex, each in a folder of its own, through the tool's own setting for it. You sign in on the tool's own screen. A Claude Code conversation can go on with another account, after you say yes.
- An account for a folder: new agents in it and below use that one. The dialog shows which account an agent gets, and why, before it starts.
- A card when the account of an agent is at its limit, which begins at 98 percent (what you may pay for beyond your plan, Bellboard does not know): go on with another account that has room, start a new agent with it, or wait. Nothing happens until you click.
- When the file with your accounts and rules cannot be read, Bellboard says so and changes nothing in it. Until it can be read, no rule counts, and the dialog shows which account a new agent gets. An earlier conversation of Claude Code then goes on only with an account that you choose yourself. The same with the file of your settings: until it can be read, nothing in it is changed, and Bellboard neither looks for a new version nor asks the tools who is signed in and how much is used.

**What goes out**

- Until now Bellboard made no network requests at all. It now asks GitHub about a new version, when it starts and once a day. It also asks the tools' own programs who is signed in and how much is used: Codex and Antigravity every five minutes, Claude Code at most every 30 minutes for each account, and sooner when you add an account, sign in or press "Look again". You can turn off both in Settings. What Bellboard runs without a switch is listed there too, such as `claude agents --json` every 30 seconds, which finds agents that run in the background, as before.

**Quieter and lighter**

- The window costs little while nothing happens, and draws nothing while nobody looks. `node tests/cost.mjs` measures it on a Mac.
- A terminal that writes faster than the window can draw no longer fills the memory, and it still answers Ctrl+C.
- Settings lists the agents in the window that have been idle for 10 minutes or more, with the memory they hold and a button to close each. Bellboard closes none by itself.
- A terminal that opens by itself takes the keys from nothing that you are doing, and one press of Enter does one thing.
- On a Mac too, only one copy of Bellboard runs at a time: a second one brings the first to the front and ends.

**What it needs**

- macOS 13.3 or later. Earlier versions named macOS 12, but the terminal in their window already needed the WebKit that came with macOS 13.3.

The Windows installer is not signed yet, so Windows shows a warning the first time: choose "More info", then "Run anyway".

## 0.3.0

This version was not published. All of it came with 0.4.0, where some of it is different: what stands there counts.

**Your accounts and how much is used**

- The icon's menu and the window show the limits of your plans in Claude Code, Codex and Antigravity; the window also says when they start again. On a Mac they can stand beside the icon in the menu bar (Settings).
- Several accounts for Claude Code and Codex, each in a folder of its own, through the tool's own setting for it. You sign in on the tool's own screen.
- Choose the account for new agents from the menu, or for one agent when you open it.
- A Claude Code conversation can go on with another account, after you say yes, and stays with it. Bellboard never changes accounts by itself.

**New versions with one click**

- When a new version is out, an "Update" button appears in the window and in the icon's menu. It asks first when agents run in the window, and it installs only a file with the right signature.

**What goes out**

- Until now Bellboard made no network requests at all. It now asks GitHub about a new version, when it starts and once a day, and asks the tools' own programs every five minutes how much is used. You can turn off both in the settings.

If you have 0.1 or 0.2, please download this version once by hand. After that the button does it.

The Windows installer is not signed yet, so Windows shows a warning the first time: choose "More info", then "Run anyway".

## 0.2.0

**It reaches you when you are not looking**

- A notification when an agent needs you, and if you like also when one is done. A click opens that agent.
- Close the window and the agents go on. An icon in the menu bar (Windows: the notification area) shows how many wait for you and lists them.
- When you come back: what finished or ended while you were away.
- How long each agent has waited, worked or been idle. The longest wait is on top.

**More than Claude Code**

- Codex, Antigravity and other tools inside Bellboard light up when they wait for you. They report it through OSC 7501, an open standard, or with a terminal bell.
- Approvals of Codex can be answered on the card with one click. The number is sent only while the same question is still on its screen.

**Your phone, through the makers' own apps**

- Turn on Remote Control of Claude Code or Antigravity for a new agent, or for one that is idle.

**Earlier conversations**

- Find, read and go on with past conversations in Claude Code, Codex and Antigravity.

**Also**

- Quitting from the Dock now asks first when agents run in the window.
- Opening Bellboard a second time on Windows brings the open window to the front.

The Windows installer is not signed yet, so Windows shows a warning the first time: choose "More info", then "Run anyway".

## 0.1.0

The first release.

- One board for every coding agent on the computer, grouped by project, with filters, search and meters.
- An agent that waits for you comes up at the top of the window. For Claude Code inside Bellboard, the question is there too and one click answers it.
- Real terminals in the window. A session that runs elsewhere can be read, brought to the front, or moved in.
- Stop a session, or remove a background session that stalled.
- Claude Code, Codex and Antigravity with their current step; twelve more tools as "open".
- macOS 12 or later (Apple silicon and Intel) and Windows 10 or later. English and 繁體中文.

The Mac app is signed and checked by Apple. The Windows installer is not signed yet, so Windows shows a warning the first time: choose "More info", then "Run anyway".
