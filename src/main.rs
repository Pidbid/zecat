mod sessions;

use ksni::blocking::TrayMethods;
use ksni::menu::{StandardItem, SubMenu};
use ksni::{MenuItem, Tray};
use sessions::{Action, Session, State};
use std::env;
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Sender};

#[derive(Clone, Copy)]
struct Language(bool);

impl Language {
    fn detect() -> Self {
        let locale = ["ZECAT_LANG", "LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"]
            .iter()
            .find_map(|key| env::var(key).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        Self(locale.split([':', '_', '-', '.', '@']).next() == Some("zh"))
    }

    fn text(self, en: &'static str, zh: &'static str) -> &'static str {
        if self.0 { zh } else { en }
    }

    fn action(self, action: Action) -> &'static str {
        match action {
            Action::Kill => self.text("Kill session", "关闭会话"),
            Action::Delete => self.text("Delete session", "删除会话"),
            Action::KillDelete => self.text("Kill and delete", "关闭并删除"),
        }
    }

    fn consequence(self, action: Action) -> &'static str {
        match action {
            Action::Kill => self.text(
                "Running programs will stop. Any saved session data will be kept.",
                "正在运行的程序将停止，已保存的会话数据将保留。",
            ),
            Action::Delete => self.text(
                "Saved session data will be permanently deleted.",
                "已保存的会话数据将被永久删除。",
            ),
            Action::KillDelete => self.text(
                "Running programs will stop and saved session data will be permanently deleted.",
                "正在运行的程序将停止，已保存的会话数据将被永久删除。",
            ),
        }
    }
}

enum Request {
    Refresh,
    Open(Session),
    TerminalError(String),
    Act(Action, String),
    Quit,
}

struct Panel {
    lang: Language,
    sessions: Result<Vec<Session>, String>,
    tx: Sender<Request>,
    busy: bool,
}

impl Panel {
    fn action_item(&self, action: Action, name: String) -> MenuItem<Self> {
        StandardItem {
            label: format!("{}…", self.lang.action(action)),
            enabled: !self.busy,
            activate: Box::new(move |panel: &mut Self| {
                if !panel.busy {
                    panel.busy = true;
                    let _ = panel.tx.send(Request::Act(action, name.clone()));
                }
            }),
            ..Default::default()
        }
        .into()
    }

    fn session_item(&self, session: &Session) -> MenuItem<Self> {
        let (status, actions): (_, &[Action]) = match session.state {
            State::Running => (
                self.lang.text("Running", "运行中"),
                &[Action::Kill, Action::KillDelete],
            ),
            State::Exited => (self.lang.text("Exited", "已退出"), &[Action::Delete]),
        };
        let label = match session.state {
            State::Running => self.lang.text("Open", "打开"),
            State::Exited => self.lang.text("Restore and open", "恢复并打开"),
        };
        let target = session.clone();
        let open = StandardItem {
            label: label.into(),
            enabled: !self.busy,
            activate: Box::new(move |panel: &mut Self| {
                if !panel.busy {
                    let _ = panel.tx.send(Request::Open(target.clone()));
                }
            }),
            ..Default::default()
        };
        SubMenu {
            label: format!("{}  ·  {status}", session.name.replace('_', "__")),
            submenu: std::iter::once(open.into())
                .chain(
                    actions
                        .iter()
                        .map(|a| self.action_item(*a, session.name.clone())),
                )
                .collect(),
            ..Default::default()
        }
        .into()
    }
}

impl Tray for Panel {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "zecat".into()
    }
    fn icon_name(&self) -> String {
        "zecat".into()
    }
    fn title(&self) -> String {
        "Zecat".into()
    }

    fn menu_about_to_show(&mut self) {
        if !self.busy {
            let _ = self.tx.send(Request::Refresh);
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let msg = |label| {
            StandardItem {
                label,
                enabled: false,
                ..Default::default()
            }
            .into()
        };
        let mut items = match &self.sessions {
            Ok(list) if list.is_empty() => vec![msg(self
                .lang
                .text("No Zellij sessions", "没有 Zellij 会话")
                .into())],
            Ok(list) => list.iter().map(|s| self.session_item(s)).collect(),
            Err(reason) => vec![
                msg(self
                    .lang
                    .text("Cannot list Zellij sessions", "无法列出 Zellij 会话")
                    .into()),
                msg(reason.replace('_', "__")),
            ],
        };
        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: self.lang.text("Refresh", "刷新").into(),
                enabled: !self.busy,
                activate: Box::new(|p: &mut Self| {
                    let _ = p.tx.send(Request::Refresh);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: self.lang.text("Quit", "退出").into(),
                enabled: !self.busy,
                activate: Box::new(|p: &mut Self| {
                    let _ = p.tx.send(Request::Quit);
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

fn confirm(lang: Language, action: Action, name: &str) -> Result<bool, String> {
    let title = format!("Zecat — {}", lang.action(action));
    let text = format!(
        "{} “{name}”?\n\n{}",
        lang.action(action),
        lang.consequence(action)
    );
    let status = Command::new("zenity")
        .args([
            "--question",
            "--default-cancel",
            "--no-markup",
            "--title",
            &title,
            "--text",
            &text,
            "--ok-label",
            lang.action(action),
            "--cancel-label",
            lang.text("Cancel", "取消"),
        ])
        .status()
        .map_err(|e| format!("zenity: {e}"))?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!("zenity: {status}")),
    }
}

fn report_error(lang: Language, reason: &str) {
    eprintln!("Zecat: {reason}");
    let _ = Command::new("zenity")
        .args([
            "--error",
            "--no-markup",
            "--title",
            "Zecat",
            "--text",
            &format!("{}\n\n{reason}", lang.text("Operation failed", "操作失败")),
            "--ok-label",
            lang.text("Close", "关闭"),
        ])
        .status();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is missing")?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(PathBuf::from(runtime).join("zecat.lock"))?;
    match lock.try_lock() {
        Ok(()) => (),
        Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
        Err(std::fs::TryLockError::Error(err)) => return Err(err.into()),
    }
    let lang = Language::detect();
    let (tx, rx) = mpsc::channel();
    let panel = Panel {
        lang,
        sessions: sessions::list(),
        tx: tx.clone(),
        busy: false,
    };
    // Autostart can precede GNOME Shell's AppIndicator extension at login.
    let handle = panel.assume_sni_available(true).spawn()?;
    for request in rx {
        let finished_action = matches!(request, Request::Act(..));
        match request {
            Request::Quit => break,
            Request::Refresh => (),
            Request::Open(target) => match sessions::list() {
                Ok(current) if current.contains(&target) => {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        if let Err(reason) = sessions::open(&target.name) {
                            let _ = tx.send(Request::TerminalError(reason));
                        }
                    });
                }
                Ok(_) => report_error(lang, lang.text("The session list has changed. Reopen the menu and select the session again.", "会话列表已改变。请重新打开菜单并选择会话。")),
                Err(reason) => report_error(lang, &reason),
            },
            Request::TerminalError(reason) => report_error(lang, &reason),
            Request::Act(action, name) => match confirm(lang, action, &name) {
                Ok(false) => (),
                Ok(true) => {
                    if let Err(reason) = sessions::apply(action, &name) {
                        report_error(lang, &reason);
                    }
                }
                Err(reason) => report_error(lang, &reason),
            },
        }
        let sessions = sessions::list();
        if handle
            .update(|p| {
                p.sessions = sessions;
                if finished_action {
                    p.busy = false;
                }
            })
            .is_none()
        {
            return Err(io::Error::other("tray service stopped").into());
        }
    }
    handle.shutdown().wait();
    Ok(())
}
