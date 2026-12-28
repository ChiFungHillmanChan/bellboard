# Security

Bellboard reads what your agents wrote and can type into their terminals, so a mistake here matters.

**To report a problem:** use "Report a vulnerability" under the Security tab of this repository if it is there. If not, open an issue that says only that you found a security problem, without the details, and you will be asked for them in private.

The latest release is the one that gets fixes.

## What it can do

- It reads the session records of Claude Code, Codex and Antigravity in your home folder, the `statusLine` entry in the settings of Claude Code, and the list of running programs. It asks your login shell for its `PATH` and for the folders that it names for Claude Code and Codex, nothing else. It does not read key files or login files.
- It writes only in its own folder: its settings, a small start script when you open an agent in your own terminal app, the last known limits of your plans, which accounts you added and chose, which conversations you moved to another account, which agents of your own you added, and a settings file for Claude Code. Sessions of Claude Code that you open in Bellboard get that file through `--settings`, for that session only. It has two things in it. One is a hook that does nothing, because Claude Code writes a question down before you answer it only when there is such a hook. The other is a status line, because Claude Code tells how much of a plan is used only there: Bellboard's own program writes down the percentages and the time they start again, nothing else, and then becomes the status line that you have in your Claude Code settings, so it still appears. When a project brings a status line of its own, Bellboard leaves that alone.
- It writes nothing in the folders of your tools. When you add an account it makes one empty folder for it, such as `~/.claude-work`. The tools themselves keep writing their own records, as always.
- It never reads, copies or moves a sign-in. To know who is signed in and how much is used it asks the tools: `claude auth status`, the app server of `codex` (it reads the account and the limits, nothing more), and `agy usage`. It does so when it starts, every five minutes, and while you sign in to another account, and you can turn it off. The tools may ask their makers for the answer. The address of an account is shown in the window only, never in the menu, and it is not written down; a number made from it tells whether the same person is still signed in.
- "Sign in" runs the tool's own command in a plain terminal in the window. Bellboard types nothing there, and writes nothing down of what you type or of what the terminal shows.
- An agent that you add is a name, a command without a path or options, and the words that follow it to sign in. Bellboard starts that program as it starts the others, only when you ask for it.
- It never changes accounts by itself. When you let a conversation go on with another account, that account and its maker get the whole conversation, and Bellboard says so before.
- It asks GitHub when it starts and once a day whether there is a new version, like any download of a public file, and you can turn that off. It installs one only after your click, and only when the file has the signature of this project's key, which is not on GitHub. It makes no other network requests and opens no port. The tools you start in it talk to their makers as they always do.
- The phone connection is the maker's own. It is off until you turn it on for an agent, and Bellboard then only adds `--remote-control` to the command, or types the tool's own command for it: `/remote-control`, or `/remote on` for GitHub Copilot, where you press Enter yourself. From then on whoever is signed in to your account with that maker can steer that agent, and the conversation goes through the maker's servers.
- It listens to what the agents inside it report in their terminal, and gives one fixed answer, "I understand this", when a program asks. An agent decides itself what it reports, so its words are shown as plain text only.
- A notification shows the agent's name and what it asks. If others can see your screen, you can turn notifications off in the settings.
- It sends an answer to an agent only after it has read the question again and seen it on that agent's screen.
- On a Mac it asks for permission to control Terminal or iTerm the first time you ask it to show or close a window there.
