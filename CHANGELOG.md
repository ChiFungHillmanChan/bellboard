# Changelog

## Not released yet

**More agents on the board**

- Agents that [claude-swap](https://pypi.org/project/claude-swap/) has started are shown. Its accounts are not offered for new agents.
- On a Mac, conversations that the Codex desktop app has open are shown, to read. You answer and stop them in that app.
- Muse Code is one of the tools, found by the name of its command. It has not been tried with the real program yet.

**Your own agent, and signing in**

- Add an agent of your own in Settings, under Agents, with a name and its command. It needs no code.
- "Sign in" runs the tool's own command in a terminal in the window. Bellboard has no sign-in page and sees no password.

**On your phone**

- "Continue on phone" for GitHub Copilot types its own command, and you press Enter. This has not been tried with the real program yet.

## 0.3.0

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
