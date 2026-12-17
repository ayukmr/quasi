use crate::{prompt, utils};
use crate::tools::Tool;

use std::env;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int};
use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use anyhow::{Result, bail};
use bat::{Input, PrettyPrinter};
use regex::Regex;
use serde_json::Value;

static STYLE: OnceLock<String> = OnceLock::new();

unsafe extern "C" {
    fn glamour_render(md: *const c_char, style: *const c_char, width: c_int) -> *mut c_char;
    fn glamour_free(p: *const c_char);
}

pub fn glamour(text: &str) -> String {
    glamour_internal(text).unwrap_or(text.to_string())
}

pub fn glamour_internal(text: &str) -> Result<String> {
    let md = CString::new(text)?;
    let stl = STYLE.get_or_init(|| env::var("QUASI_STYLE").unwrap_or("dark".to_string())).clone();
    let style = CString::new(stl)?;
    let cols = utils::size().0;

    unsafe {
        let ptr = glamour_render(md.as_ptr(), style.as_ptr(), cols as c_int);
        if ptr.is_null() {
            bail!("rendering error");
        }

        let out = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        glamour_free(ptr);

        let fmt = out.lines()
            .map(|l| l.strip_prefix("  ").unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string();

        Ok(fmt)
    }
}

fn bat<'a>(input: Input<'a>) -> PrettyPrinter<'a> {
    let mut printer = PrettyPrinter::new();
    printer
        .input(input)
        .theme("TwoDark");

    printer
}

pub fn bat_file(text: &str, file: &str) -> String {
    let mut syn = String::new();
    let _ = bat(Input::from_bytes(text.as_bytes()).name(file))
        .print_with_writer(Some(&mut syn));

    syn.trim().to_string()
}

pub fn bat_lang(text: &str, lang: &str) -> String {
    let mut syn = String::new();
    let _ = bat(Input::from_bytes(text.as_bytes()))
        .language(lang)
        .print_with_writer(Some(&mut syn));

    syn.trim().to_string()
}

pub fn tokens(n: u32) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f32 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}k", n / 1000)
    } else if n >= 1000 {
        format!("{:.1}k", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

pub fn prompt(s: &str) -> String {
    wrap(s, (None, "\x1b[35m┃\x1b[0m ", None))
}

pub fn wrap(s: &str, prefixes: (Option<&str>, &str, Option<&str>)) -> String {
    let cont = prefixes.1;
    let start = prefixes.0.unwrap_or(cont);
    let end = prefixes.2.unwrap_or(cont);

    let chars: Vec<char> = s.chars().collect();
    let mut iter = chars.iter().peekable();
    let mut out = Vec::new();

    let esc = Regex::new(r"\x1b\[[0-9;]*m").unwrap();

    let cols = utils::size().0 - 1;
    let mut cur = String::new();
    let mut first = true;

    while let Some(ch) = iter.peek() {
        let new = format!("{cur}{ch}");
        let prefix = if first { start } else { cont };
        let fits = cols as isize - ansi_width::ansi_width(&new) as isize >= ansi_width::ansi_width(prefix) as isize;

        if ch != &&'\n' && fits {
            cur = new;
        } else {
            out.push(cur);
            let last = out.last().unwrap();

            let reset = last.find("\x1b[0m").map_or(0, |i| i + 1);
            cur = esc.find_iter(&last[reset..]).map(|m| m.as_str()).collect::<Vec<_>>().join("");

            first = false;
        }

        if ch == &&'\n' || fits {
            iter.next().unwrap();
        }
    }
    if !cur.is_empty() || chars.last().is_some_and(|c| c == &'\n') {
        out.push(cur);
    }

    let len = out.len();

    out
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let prefix = if i == 0 {
                start
            } else if i == len - 1 {
                end
            } else {
                cont
            };

            format!("{prefix}{l}\x1b[0m")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn rows(s: &str) -> usize {
    let cols = utils::size().0;
    s.split("\n").map(|l| ansi_width::ansi_width(l).max(1).div_ceil(cols)).sum()
}

pub fn thinking(full: &str) -> String {
    let wrapped = wrap(full, (None, "", None));
    let lines: Vec<&str> = wrapped.split("\n").collect();

    let mut shown = lines[lines.len().saturating_sub(utils::size().1 / 3)..]
        .iter()
        .map(|l| if l.trim().is_empty() { String::new() } else { format!("\x1b[2m{l}\x1b[0m") })
        .collect::<Vec<_>>();

    let hidden = lines.len() - shown.len();
    if hidden > 0 {
        shown.insert(0, format!(
            "\x1b[1;2m󱥸 {} more line{}...\x1b[0m",
            hidden,
            if hidden == 1 { "" } else { "s" },
        ));
    }

    shown.join("\n").to_string()
}

pub fn tool(name: &str, tool: Option<&Tool>, input: &HashMap<String, Value>) -> (String, bool) {
    let disp = tool.and_then(|t| (t.render)(input.clone()).ok());

    let (s, fb) = disp
        .map_or_else(
            || {
                let mut args: Vec<(&String, &Value)> = input.iter().collect();
                args.sort_unstable_by_key(|(k, _)| *k);

                let joined = args
                    .into_iter()
                    .map(|(k, v)| format!("{k}: \x1b[36m{v}\x1b[0m"))
                    .collect::<Vec<_>>()
                    .join(", ");

                (format!("\x1b[1m{name}\x1b[0m({})", joined), true)
            },
            |d| (d, false),
        );

    (wrap(&s, (Some("◼ "), "┃ ", Some("┗ "))), fb)
}

#[derive(Clone)]
pub struct Renderer {
    state: Arc<Mutex<State>>,
}

struct State {
    t: usize,
    status: Option<String>,
    start: Instant,
    fresh: bool,
    last: String,
    queue: String,
}

#[derive(Clone)]
pub enum Decision {
    Confirm,
    ConfirmAll,
    Deny(String),
    DenyAll,
}
impl Decision {
    pub fn deny_reason(&self) -> Option<&str> {
        match self {
            Decision::Deny(reason) => Some(reason),
            Decision::DenyAll => Some("denied all"),
            _ => None,
        }
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                t: 0,
                status: None,
                start: Instant::now(),
                fresh: false,
                last: String::new(),
                queue: String::new(),
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn set_status(&self, status: Option<&str>) {
        let state = &mut *self.state();

        match (status, state.status.is_some()) {
            (Some(_), false) => {
                state.fresh = true;
            }
            (None, true) => {
                state.queue += if state.fresh {
                    "\r\x1b[J"
                } else {
                    "\r\x1b[J\x1b[A"
                };
            }
            _ => {}
        }

        state.status = status.map(str::to_string);
        state.start = Instant::now();
    }

    pub fn write_full(&self, full: &str) {
        let state = &mut *self.state();

        let start = state.last.chars()
            .zip(full.chars())
            .take_while(|(o, n)| o == n)
            .map(|(c, _)| c.len_utf8())
            .sum();

        let line_start = full[..start].rfind("\n").map_or(0, |n| n + 1);
        let tail = &full[line_start..];

        let up = rows(&state.last[line_start..]);

        if !state.fresh {
            state.queue += &format!("\x1b[{up}A");
        }
        state.queue += "\r\x1b[J";
        state.fresh = false;

        state.queue += &format!("{tail}\n");
        state.last = full.to_string();
    }

    pub fn write_line(&self, s: &str) {
        self.state().queue += &format!("\r\x1b[2K{s}\n");
    }

    pub fn write_check(&self, s: &str) {
        self.write_line(&format!("\x1b[32m󰄬\x1b[0m {s}"));
    }

    pub fn write_cross(&self, s: &str) {
        self.write_line(&format!("\x1b[31m󰅖\x1b[0m {s}"));
    }

    pub fn flush(&self) {
        let state = &mut *self.state();

        print!("\x1b[?2026h{}\x1b[?2026l", state.queue);
        let _ = io::stdout().flush();

        state.queue.clear();
    }

    pub fn reset(&self) {
        self.write_line("");
        self.flush();
        self.state().t = 0;
    }

    pub fn tick(&self) {
        let empty = {
            let state = &mut *self.state();

            if let Some(status) = &state.status {
                state.t = (state.t + 1) % 30;

                let elapsed = state.start.elapsed();

                let line = format!(
                    "\x1b[35m{}\x1b[0m {status}... \x1b[2m({}s)\x1b[0m",
                    if (elapsed.as_millis() % 1000) / 500 == 1 { " " } else { "•" },
                    elapsed.as_secs(),
                );
                state.queue += &format!("\r\x1b[2K{line}");

                let up = rows(&line) - 1;
                if up > 0 {
                    state.queue += &format!("\x1b[{up}A");
                }
            }

            state.queue.is_empty()
        };

        if !empty {
            self.flush();
        }
    }

    pub fn decision(&self, name: &str) -> Decision {
        self.flush();
        let _guard = self.state();

        utils::flush_input();

        let first = format!("\x1b[31m{name}?⟩\x1b[0m ");
        let cont = format!("\x1b[31m{}┃\x1b[0m ", " ".repeat(ansi_width::ansi_width(&first) - 2));

        loop {
            if let Ok(s) = prompt::prompt(None, Some("y/n/A/X/reason"), (first.as_str(), cont.as_str()), &[], false) {
                let ans = s.trim();
                if ans.is_empty() {
                    continue;
                }
                let lower = ans.to_lowercase();

                return if lower == "y" || lower == "yes" {
                    Decision::Confirm
                } else if ans == "A" || ans == "ALL" {
                    Decision::ConfirmAll
                } else if lower == "n" || lower == "no" {
                    Decision::Deny("no reason given".to_string())
                } else if ans == "X" || ans == "XALL" {
                    Decision::DenyAll
                } else {
                    Decision::Deny(ans.to_string())
                };
            }
        }
    }

    pub fn finish(&self) {
        let state = &mut *self.state();

        state.queue += "\n";
        state.last.clear();
    }
}

pub struct StatusGuard {
    renderer: Renderer,
}
impl StatusGuard {
    pub fn new(renderer: Renderer) -> Self {
        Self { renderer }
    }
}
impl Drop for StatusGuard {
    fn drop(&mut self) {
        self.renderer.set_status(None);
    }
}
