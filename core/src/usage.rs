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
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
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

/// Who is signed in. The limits come from the status line. It says its version first, each time: it can have been put
/// back to an older one since. That question is for the program alone and not for an account of it.
pub fn ask_claude(claude: &Path, programs: &Programs, home: &Path, account: &Account) -> Option<Usage> {
    let ask = |words: &[&str]| answer_within(command(claude, programs, home, Some(account), words), TIMEOUT).ok();
    let (good, said) = ask(&["--version"])?;
    if !good || !is_new_enough(&said) {
        return Some(Usage { too_old: true, ..Usage::default() });
    }
    claude_account(&ask(&["auth", "status"])?.1)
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

    /// It writes down all that it is asked.
    #[cfg(unix)]
    #[test]
    fn an_old_claude_is_not_asked_who_is_signed_in() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        let programs = Programs::from_dirs(vec!["/usr/bin".into(), "/bin".into()]);
        let account = Account { tool: crate::tools::CLAUDE, name: "work".into(), folder: dir.path().join(".claude-work"), told: false };
        let script = r#"#!/bin/sh
echo "$*, ${CLAUDE_CONFIG_DIR##*/}" >> asked
case "$1" in --version) . ./version ;; auth) echo '{"loggedIn":true,"email":"me@example.com"}' ;; esac
"#;
        std::fs::write(&claude, script).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ask = |version: &str| {
            std::fs::write(dir.path().join("version"), version).unwrap();
            let _ = std::fs::remove_file(dir.path().join("asked"));
            let usage = ask_claude(&claude, &programs, dir.path(), &account);
            (usage, std::fs::read_to_string(dir.path().join("asked")).unwrap())
        };
        let old = Usage { too_old: true, ..Usage::default() };
        for version in ["echo '2.1.316 (Claude Code)'", "echo hello", "echo '2.1.400 (Claude Code)'; exit 1", "exit 0"] {
            assert_eq!(ask(version), (Some(old.clone()), "--version, .claude-work\n".into()), "{version}");
        }
        let (usage, asked) = ask("echo '2.1.317 (Claude Code)'");
        assert_eq!((usage.unwrap().signed_in, asked.as_str()), (Some(true), "--version, .claude-work\nauth status, .claude-work\n"));
        assert_eq!(ask_claude(&dir.path().join("gone"), &programs, dir.path(), &account), None, "it said nothing, so what is known stands");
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
        let account = Account { tool: crate::tools::CODEX, name: "lab".into(), folder: dir.path().join(".codex-lab"), told: false };
        let started = Instant::now();
        let usage = ask_codex(&codex, &programs, dir.path(), &account, 77).unwrap();
        assert_eq!(usage, Usage { signed_in: Some(true), plan: "pro".into(), email: ".codex-lab".into(), limits: vec![limit("", 300, 7.0, Some(9))], at: Some(77), too_old: false });
        assert!(started.elapsed() < Duration::from_secs(10), "it does not wait for the program to end");
    }
}
