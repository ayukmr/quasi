use std::{env, io, mem};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};

use anyhow::{Result, bail};
use nix::libc;
use nix::pty::Winsize;
use nix::sys::termios::{self, LocalFlags};
use ureq::Agent;

static AGENT: LazyLock<Mutex<Agent>> = LazyLock::new(|| Mutex::new(build()));

pub fn build() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn http() -> Agent {
    AGENT.lock().unwrap().clone()
}

pub fn abort_http() {
    let old = mem::replace(&mut *AGENT.lock().unwrap(), build());
    old.shutdown();
}

pub fn home() -> PathBuf {
    env::home_dir().unwrap()
}

pub fn config_dir() -> PathBuf {
    home().join(".config/quasi")
}

pub fn state_dir() -> PathBuf {
    home().join(".local/state/quasi")
}

pub fn cache_dir() -> PathBuf {
    home().join(".cache/quasi")
}

pub fn provider_dir() -> PathBuf {
    config_dir().join("provider")
}

pub fn tools_dir() -> PathBuf {
    config_dir().join("tools")
}

pub fn session_file(name: &str) -> Result<PathBuf> {
    let safe = !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0']);
    if !safe {
        bail!("invalid session name \"{name}\"");
    }

    Ok(state_dir().join(format!("{name}.json")))
}

pub fn expand_tilde(p: &str) -> PathBuf {
    PathBuf::from(shellexpand::tilde(p).to_string())
}

pub fn compact_tilde(p: &Path) -> String {
    let home = home();

    if let Ok(rest) = p.strip_prefix(home) {
        PathBuf::from("~").join(rest)
    } else {
        p.to_path_buf()
    }.to_string_lossy().to_string()
}

pub fn set_echo(on: bool) {
    let Ok(mut cfg) = termios::tcgetattr(io::stdin()) else {
        return;
    };
    if on {
        cfg.local_flags.insert(LocalFlags::ECHO);
    } else {
        cfg.local_flags.remove(LocalFlags::ECHO);
    }
    let _ = termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, &cfg);
}

pub fn size() -> (usize, usize) {
    let mut size = Winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let res = unsafe {
        libc::ioctl(
            io::stdout().as_raw_fd(),
            libc::TIOCGWINSZ,
            &mut size,
        )
    };

    if res == 0 && size.ws_col > 0 && size.ws_row > 0 {
        (size.ws_col as usize, size.ws_row as usize)
    } else {
        (80, 24)
    }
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

pub fn flush_input() {
    let _ = termios::tcflush(io::stdin(), termios::FlushArg::TCIFLUSH);
}
