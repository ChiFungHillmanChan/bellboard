# Security

Bellboard reads what your agents wrote and can type into their terminals, so a mistake here matters.

**To report a problem:** use "Report a vulnerability" under the Security tab of this repository if it is there. If not, open an issue that says only that you found a security problem, without the details, and you will be asked for them in private.

The latest release is the one that gets fixes.

## What it can do

- It reads the session records of Claude Code, Codex and Antigravity in your home folder, and the list of running programs. It does not read key files or login files.
- It writes only in its own folder: its settings (language and how often to refresh), a small start script when you open an agent in your own terminal app, and a file with one hook that does nothing. Claude Code sessions that you open in Bellboard get that file through `--settings`, for that session only, because Claude Code writes a question down before you answer it only when there is such a hook. It writes nothing in the folders of your tools. The tools themselves keep writing their own records, as always.
- It makes no network requests and opens no port. The tools you start in it talk to their makers as they always do.
- It sends an answer to an agent only after it has read the question again and seen it on that agent's screen.
- On a Mac it asks for permission to control Terminal or iTerm the first time you ask it to show or close a window there.
