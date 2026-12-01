//! Zellij session discovery and control.
//!
//! Everything goes through the `zellij` CLI directly (no shell), and every
//! destructive command passes the session name as the final positional
//! argument after `--`, so a name that starts with `-` can never be
//! interpreted as an option. Session names are matched by Zellij exactly
//! (verified: killing `foo` leaves `foo-2` running).
//!
//! The binary is taken from `ZELLIJ_BIN` when set, otherwise from `PATH`.
//! When `PATH` has no `zellij`, `$HOME/.local/bin/zellij` is used if present
//! so the tray still works when it is started from a desktop launcher whose
//! `PATH` omits per-user binaries.
//!
//! Output is read from `zellij list-sessions --no-formatting`. Zellij 0.45.0
//! prints `"{name} {[Created ... ago]} {suffix}"`, where the suffix is empty
//! for a running session, `(current)` for the invoking session, or
//! `(EXITED - attach to resurrect)` for a resurrectable one:
//!
//! ```text
//! work [Created 2h 3m 4s ago]
//! work [Created 2h 3m 4s ago] (current)
//! old  [Created 2h 3m 4s ago] (EXITED - attach to resurrect)
//! ```
//!
//! The duration is `humantime 2.1.0` output for a whole-second duration, so
//! it consists only of canonical, non-zero components in the fixed order
//! `year(s)`, `month(s)`, `day(s)`, `h`, `m`, `s` (or the single special form
//! `0s`). Parsing is deliberately strict: only a complete `ago]` plus one of
//! those exact suffixes is accepted, and any other line fails the whole
//! listing rather than being guessed as running.
//!
//! With no sessions at all Zellij exits 1 and prints
//! `No active zellij sessions found.` to stderr; that is an empty list, not
//! an error.
//!
//! `delete-session --force` on a *running* session has a Zellij 0.45.0
//! quirk: the session is removed, but the command can still exit 2 after
//! printing the force-kill notice to stdout and `... not found.` to stderr.
//! That is accepted as success only when a fresh `list-sessions` proves the
//! exact target is gone; otherwise the error with its real exit code is
//! returned.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};

const NO_SESSIONS: &str = "No active zellij sessions found";
const EXITED_SUFFIX: &str = " (EXITED - attach to resurrect)";
const CURRENT_SUFFIX: &str = " (current)";
const RUNNING_SUFFIX: &str = " ";
const FORCE_KILLED_NOTICE: &str = "will be force killed and deleted";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Kill,
    Delete,
    KillDelete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Exited,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    pub state: State,
}

/// List running and resurrectable sessions in Zellij's own order.
pub fn list() -> Result<Vec<Session>, String> {
    let output = run(&["list-sessions", "--no-formatting"])?;
    if output.status.success() {
        let stdout = String::from_utf8(output.stdout)
            .map_err(|_| "zellij list-sessions returned non-UTF-8 output".to_string())?;
        return parse_list(&stdout);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let empty =
        (is_no_sessions(&stdout) || is_no_sessions(&stderr)) && !stdout.contains(" [Created ");
    if empty {
        return Ok(Vec::new());
    }
    Err(failure("list-sessions", &output.status, &stdout, &stderr))
}

/// Apply `action` to exactly the session named `name`.
pub fn apply(action: Action, name: &str) -> Result<(), String> {
    validate_name(name)?;
    let args = action_args(action, name);
    let output = run(&args)?;
    if output.status.success() {
        return Ok(());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if action == Action::KillDelete && force_delete_quirk(output.status.code(), &stdout, &stderr) {
        return match verify_deleted(name) {
            Ok(()) => Ok(()),
            Err(reason) => Err(format!(
                "{}; {reason}",
                failure(command_name(action), &output.status, &stdout, &stderr)
            )),
        };
    }
    Err(failure(
        command_name(action),
        &output.status,
        &stdout,
        &stderr,
    ))
}

fn action_args<'a>(action: Action, name: &'a str) -> Vec<&'a str> {
    match action {
        Action::Kill => vec!["kill-session", "--", name],
        Action::Delete => vec!["delete-session", "--", name],
        Action::KillDelete => vec!["delete-session", "--force", "--", name],
    }
}

fn command_name(action: Action) -> &'static str {
    match action {
        Action::Kill => "kill-session",
        Action::Delete | Action::KillDelete => "delete-session",
    }
}

/// Reject names that cannot be targeted unambiguously through a line-based
/// CLI. Everything else (spaces, `-`, non-ASCII) is valid and preserved.
fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("session name is empty".to_string());
    }
    if name.chars().any(char::is_control) {
        return Err("session name contains control characters".to_string());
    }
    Ok(())
}

fn parse_list(stdout: &str) -> Result<Vec<Session>, String> {
    let mut sessions = Vec::new();
    for line in stdout.split('\n') {
        if line.is_empty() {
            continue;
        }
        sessions.push(parse_line(line)?);
    }
    Ok(sessions)
}

fn parse_line(line: &str) -> Result<Session, String> {
    // The delimiter is appended by Zellij after the name. Splitting at the
    // last occurrence keeps names that themselves contain " [Created ".
    let Some((name, rest)) = line.rsplit_once(" [Created ") else {
        return Err(unexpected(line));
    };
    if let Err(reason) = validate_name(name) {
        return Err(format!("{} ({reason})", unexpected(line)));
    }

    let (duration, state) = if let Some(duration) = rest.strip_suffix(EXITED_SUFFIX) {
        (duration, State::Exited)
    } else if let Some(duration) = rest.strip_suffix(CURRENT_SUFFIX) {
        (duration, State::Running)
    } else if let Some(duration) = rest.strip_suffix(RUNNING_SUFFIX) {
        (duration, State::Running)
    } else {
        return Err(unexpected(line));
    };

    let Some(duration) = duration.strip_suffix(" ago]") else {
        return Err(unexpected(line));
    };
    if !canonical_duration(duration) {
        return Err(unexpected(line));
    }

    Ok(Session {
        name: name.to_string(),
        state,
    })
}

fn unexpected(line: &str) -> String {
    format!("unexpected zellij list-sessions output: {line:?}")
}

/// Whole-second `humantime 2.1.0` output as printed by Zellij 0.45.0.
fn canonical_duration(duration: &str) -> bool {
    if duration == "0s" {
        return true;
    }
    if duration.is_empty() {
        return false;
    }

    let mut last_rank = None;
    for part in duration.split(' ') {
        if part.is_empty() {
            return false;
        }
        let split = part
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(part.len());
        if split == 0 || split == part.len() {
            return false;
        }
        let digits = &part[..split];
        if digits.starts_with('0') {
            return false;
        }
        let Ok(value) = digits.parse::<u64>() else {
            return false;
        };
        let unit = &part[split..];
        let (rank, max) = match unit {
            "year" | "years" => (0, u64::MAX),
            "month" | "months" => (1, 11),
            "day" | "days" => (2, 30),
            "h" => (3, 23),
            "m" => (4, 59),
            "s" => (5, 59),
            _ => return false,
        };
        if value == 0 || value > max {
            return false;
        }
        if let Some(last) = last_rank {
            if rank <= last {
                return false;
            }
        }
        last_rank = Some(rank);

        let plural = match unit {
            "year" | "month" | "day" => Some(false),
            "years" | "months" | "days" => Some(true),
            _ => None,
        };
        if let Some(must_be_plural) = plural {
            if (value > 1) != must_be_plural {
                return false;
            }
        }
    }
    true
}

fn is_no_sessions(text: &str) -> bool {
    text.contains(NO_SESSIONS)
}

/// Zellij 0.45.0 can report a successful force delete as exit 2 once the
/// force-kill has already removed the session. Only that native quirk (the
/// success notice plus the follow-up `not found`) may be re-verified; any
/// other failure is returned as-is.
fn force_delete_quirk(exit_code: Option<i32>, stdout: &str, stderr: &str) -> bool {
    exit_code == Some(2) && stdout.contains(FORCE_KILLED_NOTICE) && stderr.contains("not found")
}

/// A non-zero force delete is successful only if the exact target is absent
/// from a fresh listing. Prefixes and other sessions never count.
fn verify_deleted(name: &str) -> Result<(), String> {
    let sessions = list().map_err(|reason| format!("could not re-list sessions: {reason}"))?;
    if target_absent(&sessions, name) {
        Ok(())
    } else {
        Err("target session is still listed".to_string())
    }
}

fn target_absent(sessions: &[Session], name: &str) -> bool {
    !sessions.iter().any(|session| session.name == name)
}

fn failure(command: &str, status: &ExitStatus, stdout: &str, stderr: &str) -> String {
    let mut details = Vec::new();
    for text in [stdout, stderr] {
        let text = text.trim();
        if !text.is_empty() {
            details.push(text);
        }
    }
    let status = match status.code() {
        Some(code) => format!("exit status {code}"),
        None => status.to_string(),
    };
    if details.is_empty() {
        format!("zellij {command} failed ({status})")
    } else {
        format!("zellij {command} failed ({status}): {}", details.join("\n"))
    }
}

pub fn open(name: &str) -> Result<(), String> {
    validate_name(name)?;
    let status = Command::new("xdg-terminal-exec")
        .arg("--")
        .arg(configured_bin())
        .args(["attach", "--", name])
        .env_remove("ZELLIJ")
        .env_remove("ZELLIJ_SESSION_NAME")
        .status()
        .map_err(|err| format!("xdg-terminal-exec: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("xdg-terminal-exec: {status}"))
    }
}

fn run(args: &[&str]) -> Result<Output, String> {
    let bin = configured_bin();
    Command::new(&bin)
        .args(args)
        .output()
        .map_err(|err| spawn_error(Path::new(&bin), &err))
}

fn configured_bin() -> OsString {
    use std::os::unix::fs::PermissionsExt;
    let bin = std::env::var_os("ZELLIJ_BIN")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "zellij".into());
    if Path::new(&bin).components().count() > 1 {
        return bin;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(&bin))
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .or_else(|| (bin == "zellij").then(fallback_bin).flatten())
        .map(PathBuf::into_os_string)
        .unwrap_or(bin)
}

/// Desktop launchers commonly omit `~/.local/bin` from `PATH`.
fn fallback_bin() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("HOME")?)
        .join(".local")
        .join("bin")
        .join("zellij");
    path.is_file().then_some(path)
}

fn spawn_error(program: &Path, err: &std::io::Error) -> String {
    format!(
        "cannot run {}: {err} (install Zellij, add it to PATH, or set ZELLIJ_BIN)",
        program.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running_line(duration: &str) -> String {
        format!("s [Created {duration} ago] ")
    }

    fn exited_line(duration: &str) -> String {
        format!("s [Created {duration} ago]{EXITED_SUFFIX}")
    }

    #[test]
    fn parses_running_current_and_exited() {
        let output = concat!(
            "work [Created 2h 3m 4s ago] \n",
            "current-session [Created 1s ago] (current)\n",
            "old [Created 3days 1h 2m 3s ago] (EXITED - attach to resurrect)\n",
        );
        assert_eq!(
            parse_list(output).unwrap(),
            vec![
                Session {
                    name: "work".into(),
                    state: State::Running
                },
                Session {
                    name: "current-session".into(),
                    state: State::Running
                },
                Session {
                    name: "old".into(),
                    state: State::Exited
                },
            ]
        );
    }

    #[test]
    fn preserves_names_with_spaces_and_dashes() {
        let output = "my session [Created 1s ago] \n-zecat-1 [Created 1s ago] \n";
        assert_eq!(
            parse_list(output).unwrap(),
            vec![
                Session {
                    name: "my session".into(),
                    state: State::Running
                },
                Session {
                    name: "-zecat-1".into(),
                    state: State::Running
                },
            ]
        );
    }

    #[test]
    fn splits_at_last_created_delimiter() {
        let output = "a [Created b [Created 1s ago] \n";
        assert_eq!(
            parse_list(output).unwrap(),
            vec![Session {
                name: "a [Created b".into(),
                state: State::Running
            }]
        );
    }

    #[test]
    fn accepts_canonical_humantime_durations() {
        for duration in [
            "0s",
            "1s",
            "59s",
            "1m",
            "1m 2s",
            "1h",
            "23h 59m 59s",
            "1day",
            "30days",
            "1month",
            "11months 30days 23h 59m 59s",
            "1year",
            "1year 1month 1day 1h 1m 1s",
            "2years 11months 30days 23h 59m 59s",
        ] {
            assert!(
                parse_list(&running_line(duration)).is_ok(),
                "expected canonical duration {duration:?} to parse"
            );
            assert!(
                parse_list(&exited_line(duration)).is_ok(),
                "expected exited line with {duration:?} to parse"
            );
        }
    }

    #[test]
    fn rejects_non_canonical_durations() {
        for duration in [
            "", " ", "1", "s", "1w", "1week", "1hour", "1H", "01s", "1s ", " 1s", "1 s", "1s  2m",
            "1m 1h", "1s 1s", "0m", "0s 1m", "1h 0m", "24h", "60m", "60s", "31days", "12months",
            "1years", "2year", "1s 1ms", "999ms",
        ] {
            assert!(
                parse_list(&running_line(duration)).is_err(),
                "expected non-canonical duration {duration:?} to be rejected"
            );
        }
    }

    #[test]
    fn rejects_unknown_suffixes_and_incomplete_lines() {
        for line in [
            "s [Created 1s ago]",
            "s [Created 1s ago]  ",
            "s [Created 1s ago] (current) ",
            "s [Created 1s ago] (current)x",
            "s [Created 1s ago] (RESURRECTING)",
            "s [Created 1s ago] (EXITED)",
            "s [Created 1s ago] (EXITED - attach to resurrect) extra",
            "[Created 1s ago] ",
            " [Created 1s ago] ",
            "s [Created 1s ago] \u{1b}",
            "not a session line",
        ] {
            assert!(
                parse_list(line).is_err(),
                "expected {line:?} to be rejected"
            );
        }
    }

    #[test]
    fn rejects_control_characters_in_listed_names() {
        for line in [
            "a\tb [Created 1s ago] ",
            "a\u{1b}b [Created 1s ago] ",
            "\u{1b}[32;1mbad\u{1b}[m [Created 1s ago] ",
        ] {
            assert!(
                parse_list(line).is_err(),
                "expected {line:?} to be rejected"
            );
        }
    }

    #[test]
    fn empty_output_is_empty_list() {
        assert_eq!(parse_list("").unwrap(), Vec::new());
        assert_eq!(parse_list("\n").unwrap(), Vec::new());
        assert!(is_no_sessions("No active zellij sessions found."));
    }

    #[test]
    fn targets_are_exact_and_after_double_dash() {
        assert_eq!(
            action_args(Action::Kill, "-rf"),
            ["kill-session", "--", "-rf"]
        );
        assert_eq!(
            action_args(Action::Delete, "--"),
            ["delete-session", "--", "--"]
        );
        assert_eq!(
            action_args(Action::KillDelete, "a b"),
            ["delete-session", "--force", "--", "a b"]
        );
    }

    #[test]
    fn rejects_empty_and_control_names_but_not_dashes() {
        assert!(validate_name("").is_err());
        assert!(validate_name("a\nb").is_err());
        assert!(validate_name("a\tb").is_err());
        assert!(validate_name("a\0b").is_err());
        assert!(validate_name("-rf").is_ok());
        assert!(validate_name("a b").is_ok());
        assert!(validate_name("会话").is_ok());
    }

    #[test]
    fn recognizes_only_the_native_force_delete_quirk() {
        let notice = "A session by the name \"x\" exists and is active, but will be force killed and deleted.\n";
        let not_found = "Session: \"x\" not found.\n";
        assert!(force_delete_quirk(Some(2), notice, not_found));
        assert!(!force_delete_quirk(Some(1), notice, not_found));
        assert!(!force_delete_quirk(Some(0), notice, not_found));
        assert!(!force_delete_quirk(None, notice, not_found));
        assert!(!force_delete_quirk(Some(2), "", not_found));
        assert!(!force_delete_quirk(Some(2), notice, "Permission denied\n"));
        assert!(!force_delete_quirk(Some(2), notice, ""));
    }

    #[test]
    fn absence_check_is_exact() {
        let sessions = vec![
            Session {
                name: "foo-2".into(),
                state: State::Running,
            },
            Session {
                name: "a b".into(),
                state: State::Exited,
            },
        ];
        assert!(target_absent(&sessions, "foo"));
        assert!(target_absent(&sessions, ""));
        assert!(!target_absent(&sessions, "foo-2"));
        assert!(!target_absent(&sessions, "a b"));
    }
}
