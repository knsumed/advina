//! Logging in through greetd: the login daemon checks the password (PAM) and
//! starts the session; the advina greeter only shows the screen and talks to
//! it over $GREETD_SOCK.
//!
//! Protocol: each message is a 32-bit length in native byte order followed by
//! that many bytes of JSON.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

#[derive(Debug, Clone, PartialEq)]
pub enum LoginError {
    WrongPassword,
    Other(String),
}

impl std::fmt::Display for LoginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoginError::WrongPassword => f.write_str("Wrong password"),
            LoginError::Other(e) => f.write_str(e),
        }
    }
}

pub fn encode(msg: &Value) -> Vec<u8> {
    let body = msg.to_string().into_bytes();
    let mut out = (body.len() as u32).to_ne_bytes().to_vec();
    out.extend(body);
    out
}

fn send(sock: &mut UnixStream, msg: Value) -> Result<Value, LoginError> {
    let io = |e: std::io::Error| LoginError::Other(format!("login service: {e}"));
    sock.write_all(&encode(&msg)).map_err(io)?;
    let mut len = [0u8; 4];
    sock.read_exact(&mut len).map_err(io)?;
    let mut body = vec![0u8; u32::from_ne_bytes(len) as usize];
    sock.read_exact(&mut body).map_err(io)?;
    serde_json::from_slice(&body).map_err(|e| LoginError::Other(format!("login service: {e}")))
}

/// Check the password and, if right, ask greetd to start `cmd` once the
/// greeter has quit.
pub fn login(user: &str, password: &str, cmd: Vec<String>, env: Vec<String>) -> Result<(), LoginError> {
    let path = std::env::var("GREETD_SOCK").map_err(|_| LoginError::Other("Not started by the login service (greetd)".into()))?;
    let mut sock = UnixStream::connect(&path).map_err(|e| LoginError::Other(format!("login service: {e}")))?;
    let mut reply = send(&mut sock, json!({"type": "create_session", "username": user}))?;
    let mut answered = false;
    let mut note = String::new();
    loop {
        match reply["type"].as_str() {
            Some("success") => break,
            Some("error") => {
                let _ = send(&mut sock, json!({"type": "cancel_session"}));
                return Err(if reply["error_type"] == "auth_error" {
                    LoginError::WrongPassword
                } else {
                    LoginError::Other(reply["description"].as_str().unwrap_or("Login failed").to_string())
                });
            }
            Some("auth_message") => {
                let kind = reply["auth_message_type"].as_str().unwrap_or("");
                let response = match kind {
                    // One password question; a second one (a code, a token) we cannot answer here.
                    "secret" | "visible" if !answered => {
                        answered = true;
                        Value::String(password.to_string())
                    }
                    "secret" | "visible" => {
                        let _ = send(&mut sock, json!({"type": "cancel_session"}));
                        let q = reply["auth_message"].as_str().unwrap_or("").trim().to_string();
                        return Err(LoginError::Other(format!("This account asks for more than a password ({q})")));
                    }
                    _ => {
                        note = reply["auth_message"].as_str().unwrap_or("").trim().to_string();
                        Value::Null
                    }
                };
                reply = send(&mut sock, json!({"type": "post_auth_message_response", "response": response}))?;
            }
            _ => {
                let _ = send(&mut sock, json!({"type": "cancel_session"}));
                return Err(LoginError::Other(if note.is_empty() { "Unexpected answer from the login service".into() } else { note }));
            }
        }
    }
    let reply = send(&mut sock, json!({"type": "start_session", "cmd": cmd, "env": env}))?;
    if reply["type"] == "success" {
        Ok(())
    } else {
        let _ = send(&mut sock, json!({"type": "cancel_session"}));
        Err(LoginError::Other(reply["description"].as_str().unwrap_or("The session did not start").to_string()))
    }
}

// ---------------------------------------------------------------- accounts

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub login: String,
    pub name: String,
}

/// People's accounts from /etc/passwd (not system ones).
pub fn parse_users(passwd: &str) -> Vec<User> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() < 7 {
                return None;
            }
            let uid: u32 = f[2].parse().ok()?;
            let shell = f[6];
            if !(1000..60000).contains(&uid) || shell.ends_with("nologin") || shell.ends_with("false") {
                return None;
            }
            let gecos = f[4].split(',').next().unwrap_or("").trim();
            Some(User { login: f[0].into(), name: if gecos.is_empty() { f[0].into() } else { gecos.into() } })
        })
        .collect()
}

pub fn users() -> Vec<User> {
    parse_users(&std::fs::read_to_string("/etc/passwd").unwrap_or_default())
}

fn last_user_file() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".cache/advina-greeter/last"))
}

/// Who logged in last, and with which session.
pub fn last() -> (Option<String>, Option<String>) {
    let text = last_user_file().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let mut lines = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    (lines.next(), lines.next())
}

pub fn remember(user: &str, session: &str) {
    if let Some(p) = last_user_file() {
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(p, format!("{user}\n{session}\n"));
    }
}

// ---------------------------------------------------------------- sessions

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub cmd: Vec<String>,
}

/// Name and command from a wayland-sessions .desktop file; %-codes dropped.
pub fn parse_session(id: &str, desktop: &str) -> Option<Session> {
    let mut name = None;
    let mut exec = None;
    let mut in_entry = false;
    for line in desktop.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Name=") {
            name.get_or_insert(v.to_string());
        } else if let Some(v) = line.strip_prefix("Exec=") {
            exec = Some(v.to_string());
        } else if line == "Hidden=true" || line == "NoDisplay=true" {
            return None;
        }
    }
    let cmd: Vec<String> = exec?.split_whitespace().filter(|a| !a.starts_with('%')).map(|a| a.trim_matches('"').to_string()).collect();
    if cmd.is_empty() {
        return None;
    }
    Some(Session { id: id.into(), name: name.unwrap_or_else(|| id.into()), cmd })
}

/// Wayland sessions installed, advina first.
pub fn sessions() -> Vec<Session> {
    let mut out: Vec<Session> = Vec::new();
    for dir in ["/usr/local/share/wayland-sessions", "/usr/share/wayland-sessions"] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "desktop") {
                continue;
            }
            let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if out.iter().any(|s| s.id == id) {
                continue;
            }
            if let Some(s) = std::fs::read_to_string(&path).ok().and_then(|t| parse_session(&id, &t)) {
                out.push(s);
            }
        }
    }
    if !out.iter().any(|s| s.id == "advina") {
        out.push(Session { id: "advina".into(), name: "advina".into(), cmd: vec!["advina-session".into()] });
    }
    out.sort_by_key(|s| (s.id != "advina", s.name.to_lowercase()));
    out
}

pub fn session_env(s: &Session) -> Vec<String> {
    vec!["XDG_SESSION_TYPE=wayland".into(), format!("XDG_SESSION_DESKTOP={}", s.id), format!("XDG_CURRENT_DESKTOP={}", if s.id == "advina" { "advina" } else { &s.name })]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_length_prefixed() {
        let bytes = encode(&json!({"type": "cancel_session"}));
        let len = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as usize;
        assert_eq!(len, bytes.len() - 4);
        assert_eq!(&bytes[4..], br#"{"type":"cancel_session"}"#);
    }

    #[test]
    fn only_people_accounts() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\n\
                      daemon:x:1:1::/usr/sbin:/usr/sbin/nologin\n\
                      ana:x:1000:1000:Ana Lima,,,:/home/ana:/bin/bash\n\
                      bob:x:1001:1001::/home/bob:/bin/zsh\n\
                      greeter:x:1002:1002::/var/lib/greetd:/bin/false\n\
                      nobody:x:65534:65534::/nonexistent:/usr/sbin/nologin\n";
        let users = parse_users(passwd);
        assert_eq!(users, vec![User { login: "ana".into(), name: "Ana Lima".into() }, User { login: "bob".into(), name: "bob".into() }]);
    }

    #[test]
    fn session_files() {
        let s = parse_session("sway", "[Desktop Entry]\nName=Sway\nExec=sway %U\nType=Application\n[Desktop Action x]\nName=Other\n").unwrap();
        assert_eq!(s.name, "Sway");
        assert_eq!(s.cmd, vec!["sway"]);
        assert!(parse_session("x", "[Desktop Entry]\nName=X\nExec=x\nHidden=true\n").is_none());
    }
}
