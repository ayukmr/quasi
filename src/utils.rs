use crate::sse::Content;

use std::{env, io};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Result;
use nix::sys::termios::{self, LocalFlags};

fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap())
}

pub fn config_dir() -> PathBuf {
    let home = home();
    home.join(".config/quasi")
}

pub fn state_dir() -> PathBuf {
    let home = home();
    home.join(".local/state/quasi")
}

pub fn tools_dir() -> PathBuf {
    config_dir().join("tools")
}

pub fn expand_tilde_path(p: &Path) -> PathBuf {
    let home = home();

    if let Ok(rest) = p.strip_prefix("~") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

pub fn expand_tilde(p: &str) -> PathBuf {
    expand_tilde_path(&PathBuf::from(p))
}

pub fn compact_tilde(p: &Path) -> String {
    let home = home();

    if let Ok(rest) = p.strip_prefix(home) {
        PathBuf::from("~").join(rest)
    } else {
        p.to_path_buf()
    }.to_string_lossy().to_string()
}

pub fn set_echo(on: bool) -> Result<()> {
    let mut cfg = termios::tcgetattr(io::stdin())?;
    if on {
        cfg.local_flags.insert(LocalFlags::ECHO);
    } else {
        cfg.local_flags.remove(LocalFlags::ECHO);
    }

    termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, &cfg)?;

    Ok(())
}

pub fn check(cmd: &str) -> bool {
    Command::new(cmd)
        .process_group(0)
        .args(["--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn flush_input() -> Result<()> {
    termios::tcflush(io::stdin(), termios::FlushArg::TCIFLUSH)?;
    Ok(())
}

pub fn text(s: String) -> Vec<Content> {
    vec![Content::Text { text: s, cache_control: None }]
}
