# Security

Bellboard reads what your agents wrote and can type into their terminals, so a mistake here matters.

**To report a problem:** use "Report a vulnerability" under the Security tab of this repository if it is there. If not, open an issue that says only that you found a security problem, without the details, and you will be asked for them in private.

The latest release is the one that gets fixes.

## What it can do

- It reads the session records of Claude Code, Codex and Antigravity in your home folder, the `statusLine` entry in the settings of Claude Code, yours and those of the project that an agent starts in, and the list of running programs. To find your accounts it looks in your home folder for names that begin with `.claude-` or `.codex-`, and whether `.claude.json` (Claude Code) or `sessions` (Codex) is in them. It never opens `.claude.json`. It asks your login shell for its `PATH` and for the folders that it names for Claude Code and Codex, nothing else. It does not read key files or login files.
- It writes only in its own folder: its settings, a small start script when you open an agent in your own terminal app, the last known limits of your plans, which accounts you added and chose, your rules for accounts by folder, which conversations you moved to another account, your schedules with their first messages, a log of what it did by itself, and a settings file for Claude Code. On a Mac it also hands your own status line its input through a file in the system's temporary folder that has no name and is gone at once. Sessions of Claude Code that you open in Bellboard get the settings file through `--settings`, for that session only. It has two things in it, which Claude Code runs by itself. They ask nobody anything and change none of your settings. One is a hook that does nothing, because Claude Code writes a question down before you answer it only when there is such a hook. The other is a status line, because Claude Code tells how much of a plan is used only there: Bellboard's own program writes down the percentages and the time they start again, nothing else, and then becomes the status line that you have in your Claude Code settings, so it still appears. When a project brings a status line of its own, Bellboard leaves that alone.
- It writes nothing in the folders of your tools. When you add an account it makes one empty folder for it, such as `~/.claude-work`. The tools themselves keep writing their own records, as always.
- It never reads, copies or moves a sign-in. To know who is signed in and how much is used it asks the tools: `claude auth status`, the app server of `codex` (it reads the account and the limits, nothing more), and `agy usage`. It asks Codex and Antigravity when it starts and every five minutes, and Claude Code at most every 30 minutes for each account. It asks sooner when you add an account, sign in, or press "Look again". You can turn all of it off. The tools may ask their makers for the answer.
- `claude auth status` may renew your sign-in while it runs, so Bellboard never ends it, not even when it quits itself. It does not ask a Claude Code older than 2.1.317, which could be signed out by such a question.
- The address of an account is shown in the window only, never in the menu. The answer of Claude Code, with the address and the plan, goes through a file in Bellboard's folder: on a Mac its name is removed at once, on Windows it is deleted when it is closed. What stays is a short number made from the address, to tell whether the same person is still signed in. It is a checksum and no protection: whoever can read Bellboard's folder and guesses the address can check the guess.
- It never changes accounts by itself: not at a limit, not for an agent in the line, and not for a schedule. A rule that you made for a folder decides which account a new agent there gets. When you let a conversation go on with another account, that account and its maker get the whole conversation, and Bellboard says so before.
- It asks GitHub when it starts and once a day whether there is a new version, like any download of a public file, and you can turn that off. It installs one only after your click, and only when the file has the signature of this project's key, which is not on GitHub. It makes no other network requests and opens no port. The tools you start in it talk to their makers as they always do.
- The phone connection is the maker's own. It is off until you turn it on. A switch in Settings, which is off too, ticks it for every new agent that you open in the window, and you can clear it each time. An agent that Bellboard starts by itself never follows that switch: one from the line has what you chose when you put it there, and one of a schedule has what the schedule says. Bellboard then only adds `--remote-control` to the command, or types `/remote-control` for you. From then on whoever is signed in to your account with that maker can steer that agent, and the conversation goes through the maker's servers.
- It listens to what the agents inside it report in their terminal, and gives one fixed answer, "I understand this", when a program asks whether it does. Like every terminal it also tells a program where the cursor is, what kind of terminal this is, its colours, and whether it is in front. An agent decides itself what it reports, so its words are shown as plain text only.
- A notification shows the agent's name and what it asks. If others can see your screen, you can turn notifications off in the settings.
- It sends an answer to an agent only after it has read the question again and seen it on that agent's screen.
- On a Mac it asks for permission to control Terminal or iTerm the first time you ask it to show or close a window there.

## What it does by itself

- It starts an agent in two cases, and no others. One is an agent that you put in line, once there is room. The other is a schedule that you made, tried once and switched on, at its time. Each is an ordinary agent in a terminal of the window, as you have set it up, and each start is written into the log. Both happen only while Bellboard runs, also with the window closed. Nothing is installed in your system for them, and the line is gone when Bellboard ends. Bellboard itself sends nothing anywhere for this; the tool talks to its maker as always.
- It never ends, pauses or closes an agent that runs, as long as it runs itself. The list of idle agents has a button for you. (When a start by itself has come too late, for example because the computer fell asleep at that moment, that terminal is closed again as it opens.)
- It never answers a question of a tool, also not in an agent that it has started: not whether a folder can be trusted, and not whether a command may run.

A schedule means that an agent works while nobody looks. What it may do without asking is decided by the settings of its tool, not by Bellboard.

## What it types

- **Your messages.** Bellboard types a message on the tool's own input line. It presses Enter only when two looks in a row show your text alone there, or the note that a tool puts in the place of a long text. It types nothing while the tool asks something, as far as Bellboard knows at that moment.
- **First messages** of new agents, which it types by itself, follow the same rule. If Enter cannot follow, Bellboard takes its own text back and types it once more, at most three times in all, and never takes anything back once you have pressed a key in that terminal. After that the text waits for you, and the window and the log say why.
- **Answers** that you click, and `/remote-control` when you ask for the phone.
- In a plain terminal, the one with your own shell, it types nothing of this.
- What Bellboard knows of a terminal can be some seconds old while a program writes faster than the window can draw. If a menu has opened in that time, a message can reach the menu, and a digit in it can choose something there. Enter is still pressed only when your text was seen on the input line.

## The log

What Bellboard did by itself stands in Settings under Automation, and in the file `activity.json` in its own folder: when, what happened, the name of the agent or the schedule, the tool, the folder, the account, and why. It keeps the newest 200 entries. When an agent that it had started by itself ended before its terminal was ever shown, the last lines of that terminal are there too, at most 1,000 characters. They can hold whatever stood on the screen. Nothing from a plain terminal goes into it. The log stays on your computer.
