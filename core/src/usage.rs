//! How much of a plan is used, and who is signed in: asked of the makers' own programs.
//!
//! - Codex: its own app server, `account/read` and `account/rateLimits/read`.
//! - Antigravity: `agy usage --json`.
//! - Claude Code: `claude auth status` says who is signed in. The limits it gives only to a status
//!   line, inside a session that has had an answer: see `status_line`.
//!
//! No sign-in is ever read here. What a program does not say is not known, and shown as such.

use crate::accounts::Account;
use crate::cli::{answer_within, behind, stop_all};
use crate::tools::Programs;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(15);
const HOUR: u64 = 60;
const DAY: u64 = 24 * HOUR;

/// One limit of a plan.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// The models it counts for, when a plan has several limits of one length.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub models: String,
    pub minutes: u64,
    /// Used, from 0 to 100.
    pub percent: f64,
    /// In seconds. From then on this number means nothing any more.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Nothing when the program did not say.
    pub signed_in: Option<bool>,
    pub plan: String,
    pub email: String,
    pub limits: Vec<Limit>,
    /// When the limits were read, in milliseconds.
    pub at: Option<i64>,
    /// A Claude Code that is not asked who is signed in: see `ask_claude`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub too_old: bool,
    /// It has been asked who is signed in and has not ended yet. The rest is what was known before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unanswered: bool,
}

impl Usage {
    /// Without the limits that have started again since.
    pub fn at_this_moment(mut self, now: i64) -> Self {
        self.limits.retain(|l| l.resets_at.is_none_or(|at| at * 1000 > now));
        self
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// `claude auth status` prints this also when nobody is signed in.
fn claude_account(answer: &str) -> Option<Usage> {
    let v: Value = serde_json::from_str(answer).ok()?;
    let signed_in = Some(v["loggedIn"].as_bool()?);
    Some(Usage { signed_in, plan: text(&v["subscriptionType"]), email: text(&v["email"]), ..Usage::default() })
}

/// The `rate_limits` that Claude Code gives to a status line.
pub(crate) fn claude_limits(v: &Value) -> Vec<Limit> {
    let one = |(name, minutes): (&str, u64)| {
        let limit = &v[name];
        Some(Limit { models: String::new(), minutes, percent: limit["used_percentage"].as_f64()?, resets_at: limit["resets_at"].as_i64() })
    };
    [("five_hour", 5 * HOUR), ("seven_day", 7 * DAY)].into_iter().filter_map(one).collect()
}

fn codex_limits(v: &Value) -> Vec<Limit> {
    let one = |name: &&str| {
        let limit = &v["rateLimits"][*name];
        Some(Limit { models: String::new(), minutes: limit["windowDurationMins"].as_u64()?, percent: limit["usedPercent"].as_f64()?, resets_at: limit["resetsAt"].as_i64() })
    };
    let mut list: Vec<Limit> = ["primary", "secondary"].iter().filter_map(one).collect();
    list.sort_by_key(|l| l.minutes);
    list
}

fn codex_account(v: &Value) -> Usage {
    let account = &v["account"];
    Usage { signed_in: Some(account.is_object()), plan: text(&account["planType"]), email: text(&account["email"]), ..Usage::default() }
}

/// Lines such as "Gemini Models, Weekly Limit Remaining, 80%, 2027-01-01T13:05:28Z", with tabs.
fn antigravity_limits(answer: &str) -> Option<Vec<Limit>> {
    let v: Value = serde_json::from_str(answer).ok()?;
    let one = |line: &str| {
        let mut parts = line.split('\t').map(str::trim);
        let (models, name, left) = (parts.next()?, parts.next()?, parts.next()?);
        let minutes = if name.starts_with("Weekly") { 7 * DAY } else if name.starts_with("Five Hour") { 5 * HOUR } else { return None };
        let left: f64 = left.strip_suffix('%').filter(|_| name.ends_with("Remaining"))?.parse().ok()?;
        let resets_at = parts.next().and_then(|time| crate::transcript::time_ms(&json!(time))).map(|ms| ms / 1000);
        Some(Limit { models: models.trim_end_matches("models").trim_end_matches("Models").trim().into(), minutes, percent: (100.0 - left).clamp(0.0, 100.0), resets_at })
    };
    let mut list: Vec<Limit> = v["response"].as_str()?.lines().filter_map(one).collect();
    list.sort_by(|a, b| (&a.models, a.minutes).cmp(&(&b.models, b.minutes)));
    Some(list)
}

fn command(program: &Path, programs: &Programs, home: &Path, account: Option<&Account>, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(args).current_dir(home).env("PATH", programs.path_for(program));
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(account) = account {
        account.tell(&mut command);
    }
    behind(&mut command);
    command
}

/// The first Claude Code that can be asked again and again who is signed in: an older one could sign the user out
/// during such a command.
const ASKED_SAFELY: [u64; 3] = [2, 1, 317];

/// `said`: what `claude --version` prints, as "2.1.317 (Claude Code)". Without three plain numbers in front nobody
/// knows, and then it counts as too old.
fn is_new_enough(said: &str) -> bool {
    let numbers = said.split_whitespace().next().unwrap_or_default().split('.').map(|part| part.parse().ok());
    numbers.collect::<Option<Vec<u64>>>().is_some_and(|version| version.len() == 3 && version[..] >= ASKED_SAFELY[..])
}

/// `claude auth status`, from its start until it has ended. It can be renewing the sign-in of the user, and one that is
/// ended before it has saved that can cost them the sign-in. So this app never ends it. Nobody has to wait for it either:
/// whoever has this looks now and then. When this is dropped, or the app ends, it goes on and ends by itself.
pub struct Question {
    asks: Child,
    /// It writes into a file that has no name any more. Into a pipe it could not write once the app has ended, and that
    /// could end it too.
    said: File,
}

/// What came of asking Claude Code who is signed in.
pub enum Said {
    Known(Usage),
    /// It has not ended yet.
    NotYet(Question),
    /// Nothing that anybody understands, or it did not start. What was known stands.
    Nothing,
}

impl Question {
    fn new(mut command: Command, drafts: &Path) -> io::Result<Self> {
        let said = nameless(drafts)?;
        let asks = command.stdout(said.try_clone()?).spawn()?;
        Ok(Question { asks, said })
    }

    /// Nothing while it goes on. It waits for nothing, and once it has ended the system can forget it.
    pub fn ended(&mut self) -> Option<Said> {
        if matches!(self.asks.try_wait(), Ok(None)) {
            return None;
        }
        let mut said = String::new();
        let read = self.said.rewind().and_then(|()| self.said.read_to_string(&mut said));
        Some(read.ok().and_then(|_| claude_account(&said)).map_or(Said::Nothing, Said::Known))
    }

    fn within(mut self, longest: Duration) -> Said {
        let deadline = Instant::now() + longest;
        loop {
            match self.ended() {
                Some(said) => return said,
                None if Instant::now() >= deadline => return Said::NotYet(self),
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

/// A new file in this folder that nobody finds by a name, and that is gone once the last program has closed it.
fn nameless(folder: &Path) -> io::Result<File> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(folder)?;
    let file = folder.join(format!("said-{}-{}", std::process::id(), LAST.fetch_add(1, Ordering::Relaxed)));
    let mut options = File::options();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = fs::remove_file(&file); // from an app of this number that ended in the middle of this
        let opened = options.mode(0o600).open(&file)?;
        fs::remove_file(&file)?;
        Ok(opened)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        const TEMPORARY: u32 = 0x0100; // it stays in the memory where that is possible
        options.share_mode(0).custom_flags(DELETE_ON_CLOSE | TEMPORARY).open(file)
    }
}

/// Who is signed in. The limits come from the status line. It says its version first, each time: it can have been put
/// back to an older one since. That question can be ended when it takes too long, and the one about the sign-in never:
/// after `longest` whoever asks goes on without the answer. `drafts`: where the app may write.
pub fn ask_claude(claude: &Path, programs: &Programs, home: &Path, account: &Account, drafts: &Path, longest: Duration) -> Said {
    let command = |words: &[&str]| command(claude, programs, home, Some(account), words);
    match answer_within(command(&["--version"]), TIMEOUT) {
        Ok((good, said)) if !good || !is_new_enough(&said) => Said::Known(Usage { too_old: true, ..Usage::default() }),
        Ok(_) => Question::new(command(&["auth", "status"]), drafts).map_or(Said::Nothing, |question| question.within(longest)),
        Err(_) => Said::Nothing,
    }
}

pub fn ask_antigravity(agy: &Path, programs: &Programs, home: &Path, now: i64) -> Option<Usage> {
    let (good, answer) = answer_within(command(agy, programs, home, None, &["usage", "--json"]), TIMEOUT).ok()?;
    let limits = antigravity_limits(&answer).filter(|_| good)?;
    Some(Usage { limits, at: Some(now), ..Usage::default() })
}

/// Two questions to Codex's own app server, which is then ended. It only reads.
pub fn ask_codex(codex: &Path, programs: &Programs, home: &Path, account: &Account, now: i64) -> Option<Usage> {
    let mut command = command(codex, programs, home, Some(account), &["app-server"]);
    let mut child = command.stdin(Stdio::piped()).spawn().ok()?;
    let (mut ask, said) = (child.stdin.take()?, BufReader::new(child.stdout.take()?));
    let (send, answers) = channel::<Value>();
    std::thread::spawn(move || {
        for line in said.lines().map_while(Result::ok) {
            if serde_json::from_str(&line).is_ok_and(|v| send.send(v).is_err()) {
                break;
            }
        }
    });
    let deadline = Instant::now() + TIMEOUT;
    let mut say = |v: Value| writeln!(ask, "{v}").and_then(|()| ask.flush());
    let mut usage = Usage::default();
    let mut talk = || {
        say(json!({ "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "bellboard", "title": "Bellboard", "version": env!("CARGO_PKG_VERSION") } } })).ok()?;
        let mut left = 2;
        while left > 0 {
            let v = answers.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
            match v["id"].as_u64() {
                Some(1) => {
                    say(json!({ "method": "initialized" })).ok()?;
                    say(json!({ "id": 2, "method": "account/read", "params": { "refreshToken": false } })).ok()?;
                    say(json!({ "id": 3, "method": "account/rateLimits/read" })).ok()?;
                    continue;
                }
                Some(2) if v["result"].is_object() => usage = Usage { limits: std::mem::take(&mut usage.limits), at: usage.at, ..codex_account(&v["result"]) },
                Some(3) if v["result"].is_object() => (usage.limits, usage.at) = (codex_limits(&v["result"]), Some(now)),
                Some(2 | 3) => {}
                _ => continue, // news that nobody asked for
            }
            left -= 1;
        }
        Some(())
    };
    let _ = talk();
    stop_all(&mut child);
    (usage != Usage::default()).then_some(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(models: &str, minutes: u64, percent: f64, resets_at: Option<i64>) -> Limit {
        Limit { models: models.into(), minutes, percent, resets_at }
    }

    #[test]
    fn who_is_signed_in_to_claude() {
        let yes = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"me@example.com","subscriptionType":"max","orgName":"x"}"#;
        assert_eq!(claude_account(yes), Some(Usage { signed_in: Some(true), plan: "max".into(), email: "me@example.com".into(), ..Usage::default() }));
        assert_eq!(claude_account(r#"{"loggedIn":false,"authMethod":"none"}"#), Some(Usage { signed_in: Some(false), ..Usage::default() }));
        assert_eq!(claude_account("Not logged in"), None, "an older version answers with a sentence");
    }

    #[test]
    fn only_a_claude_that_is_new_enough_is_asked() {
        for (said, may) in [("2.1.317 (Claude Code)\n", true), ("2.1.1000 (Claude Code)", true), ("2.2.0", true), ("10.0.0", true), ("2.1.316 (Claude Code)", false), ("2.0.999", false), ("1.9.999", false)] {
            assert_eq!(is_new_enough(said), may, "{said}");
        }
        for unclear in ["", "\n", "Claude Code 2.1.400", "2.1", "2.1.400.1", "2.1.400-beta", "v2.1.400", "-2.1.400"] {
            assert!(!is_new_enough(unclear), "{unclear}: a version that cannot be read is too old");
        }
    }

    /// Asks a stand-in in this folder, in the name of an account that has a folder there too.
    #[cfg(unix)]
    fn ask_stand_in(dir: &Path, script: &str, longest: Duration) -> Said {
        use std::os::unix::fs::PermissionsExt;
        let claude = dir.join("claude");
        fs::write(&claude, script).unwrap();
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
        let programs = Programs::from_dirs(vec!["/usr/bin".into(), "/bin".into()]);
        let account = Account { name: "work".into(), folder: dir.join(".claude-work"), ..crate::testkit::usual(crate::tools::CLAUDE) };
        ask_claude(&claude, &programs, dir, &account, &dir.join("data/usage"), longest)
    }

    #[cfg(unix)]
    fn known(said: Said) -> Option<Usage> {
        if let Said::Known(usage) = said { Some(usage) } else { None }
    }

    /// It writes down all that it is asked.
    #[cfg(unix)]
    #[test]
    fn an_old_claude_is_not_asked_who_is_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let ask = |version: &str| {
            let script = format!("#!/bin/sh\necho \"$*, ${{CLAUDE_CONFIG_DIR##*/}}\" >> asked\ncase \"$1\" in --version) {version} ;; auth) echo '{{\"loggedIn\":true,\"email\":\"me@example.com\"}}' ;; esac\n");
            let _ = fs::remove_file(dir.path().join("asked"));
            let usage = known(ask_stand_in(dir.path(), &script, TIMEOUT));
            (usage, fs::read_to_string(dir.path().join("asked")).unwrap())
        };
        let old = Usage { too_old: true, ..Usage::default() };
        for version in ["echo '2.1.316 (Claude Code)'", "echo hello", "echo '2.1.400 (Claude Code)'; exit 1", "exit 0"] {
            assert_eq!(ask(version), (Some(old.clone()), "--version, .claude-work\n".into()), "{version}");
        }
        let (usage, asked) = ask("echo '2.1.317 (Claude Code)'");
        assert_eq!((usage.unwrap().signed_in, asked.as_str()), (Some(true), "--version, .claude-work\nauth status, .claude-work\n"));
        assert_eq!(fs::read_dir(dir.path().join("data/usage")).unwrap().count(), 0, "nothing of the answer is left on the disk");
        assert!(matches!(ask_stand_in(dir.path(), "#!/nowhere\n", TIMEOUT), Said::Nothing), "it said nothing, so what is known stands");
    }

    /// The real one can be renewing a sign-in meanwhile, and saves that before it ends.
    #[cfg(unix)]
    #[test]
    fn who_is_signed_in_is_waited_for_and_never_ended() {
        let dir = tempfile::tempdir().unwrap();
        let there = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap_or_default();
        let until = |what: &str, look: &mut dyn FnMut() -> bool| {
            let began = Instant::now();
            while !look() {
                assert!(began.elapsed() < Duration::from_secs(20), "never happened: {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let script = r#"#!/bin/sh
[ "$1" = --version ] && { echo '2.1.400 (Claude Code)'; exit; }
tries=0; while [ ! -e go ] && [ $tries -lt 600 ]; do tries=$((tries + 1)); sleep 0.05; done
echo '{"loggedIn":true,"email":"me@example.com"}' && echo saved >> saved
"#;
        let ask = || match ask_stand_in(dir.path(), script, Duration::from_millis(300)) {
            Said::NotYet(question) => question,
            _ => panic!("it has not answered"),
        };
        let mut question = ask();
        assert!(question.ended().is_none());
        fs::write(dir.path().join("go"), "").unwrap();
        let mut said = None;
        until("it ends", &mut || {
            said = question.ended();
            said.is_some()
        });
        assert_eq!(said.and_then(known).map(|usage| usage.email).as_deref(), Some("me@example.com"), "what it says late is an answer too");
        assert_eq!(there("saved"), "saved\n");

        // As when the app ends: nobody has the question any more, and nobody reads what it says.
        fs::remove_file(dir.path().join("go")).unwrap();
        drop(ask());
        fs::write(dir.path().join("go"), "").unwrap();
        until("it has saved all the same", &mut || there("saved") == "saved\nsaved\n");
    }

    #[test]
    fn a_file_without_a_name_is_gone_when_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = [nameless(dir.path()).unwrap(), nameless(dir.path()).unwrap()];
        for (file, text) in files.iter_mut().zip(["one", "two"]) {
            file.try_clone().unwrap().write_all(text.as_bytes()).unwrap();
        }
        let read = files.map(|mut file| {
            let mut text = String::new();
            file.rewind().unwrap();
            file.read_to_string(&mut text).unwrap();
            text
        });
        assert_eq!(read, ["one", "two"]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn limits_of_claude_may_each_be_missing() {
        let both = json!({ "five_hour": { "used_percentage": 23.5, "resets_at": 1_800_000_000 }, "seven_day": { "used_percentage": 41, "resets_at": 1_800_400_000 } });
        assert_eq!(claude_limits(&both), [limit("", 300, 23.5, Some(1_800_000_000)), limit("", 10_080, 41.0, Some(1_800_400_000))]);
        assert_eq!(claude_limits(&json!({ "seven_day": { "used_percentage": 1 } })), [limit("", 10_080, 1.0, None)]);
        assert_eq!(claude_limits(&Value::Null), []);
    }

    #[test]
    fn limits_of_codex_shortest_first() {
        let v = json!({ "rateLimits": { "primary": { "usedPercent": 15, "windowDurationMins": 10_080, "resetsAt": 5 }, "secondary": { "usedPercent": 2, "windowDurationMins": 300, "resetsAt": null } } });
        assert_eq!(codex_limits(&v), [limit("", 300, 2.0, None), limit("", 10_080, 15.0, Some(5))]);
        assert_eq!(codex_limits(&json!({ "rateLimits": { "primary": null, "secondary": null } })), []);
        assert_eq!(codex_account(&json!({ "account": null })).signed_in, Some(false));
    }

    #[test]
    fn antigravity_says_what_is_left() {
        let lines = "Gemini Models\tWeekly Limit Remaining\t80%\t2027-01-01T00:00:00Z\nGemini Models\tFive Hour Limit Remaining\t100%\t\nClaude and GPT models\tWeekly Limit Remaining\t0%\t\nsomething new\nA\tDaily Limit Remaining\t5%\t\nA\tWeekly Limit Used\t5%\t";
        let answer = json!({ "status": "SUCCESS", "response": lines }).to_string();
        let expected = [limit("Claude and GPT", 10_080, 100.0, None), limit("Gemini", 300, 0.0, None), limit("Gemini", 10_080, 20.0, Some(1_798_761_600))];
        assert_eq!(antigravity_limits(&answer).unwrap(), expected, "what it does not know is left out, never guessed");
        assert_eq!(antigravity_limits("Sign in required"), None);
    }

    #[test]
    fn a_limit_that_has_started_again_is_not_shown() {
        let usage = Usage { limits: vec![limit("", 300, 90.0, Some(100)), limit("", 10_080, 20.0, Some(300)), limit("x", 1, 1.0, None)], ..Usage::default() };
        assert_eq!(usage.at_this_moment(200_000).limits.iter().map(|l| l.percent).collect::<Vec<_>>(), [20.0, 1.0]);
    }

    #[cfg(unix)]
    #[test]
    fn asks_codex_in_the_folder_of_the_account() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let codex = dir.path().join("codex");
        // Like the real one: it talks about other things in between, and stays until it is ended.
        let script = r#"#!/bin/sh
[ "$1" = app-server ] || exit 1
read -r line; echo '{"id":1,"result":{}}'
echo '{"method":"account/updated","params":{}}'
read -r line; read -r line; read -r line
echo '{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":7,"windowDurationMins":300,"resetsAt":9}}}}'
echo "{\"id\":2,\"result\":{\"account\":{\"type\":\"chatgpt\",\"email\":\"${CODEX_HOME##*/}\",\"planType\":\"pro\"}}}"
sleep 60
"#;
        std::fs::write(&codex, script).unwrap();
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
        let programs = Programs::from_dirs(vec!["/usr/bin".into(), "/bin".into()]);
        let account = Account { name: "lab".into(), folder: dir.path().join(".codex-lab"), ..crate::testkit::usual(crate::tools::CODEX) };
        let started = Instant::now();
        let usage = ask_codex(&codex, &programs, dir.path(), &account, 77).unwrap();
        assert_eq!(usage, Usage { signed_in: Some(true), plan: "pro".into(), email: ".codex-lab".into(), limits: vec![limit("", 300, 7.0, Some(9))], at: Some(77), ..Usage::default() });
        assert!(started.elapsed() < Duration::from_secs(10), "it does not wait for the program to end");
    }
}
