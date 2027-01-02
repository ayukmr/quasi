use crate::{handler, utils};
use crate::prompt::{Prompt, PromptResp};
use crate::sse::Content;
use crate::tools::ToolRender;

use std::env;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int};
use std::io::{self, Write};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use bat::{Input, PrettyPrinter};
use nix::sys::signal::{self, SaFlags, SigAction, SigHandler, SigSet, Signal};
use regex::Regex;
use serde_json::Value;
use textwrap::Options;

static RESIZED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_winch(_sig: c_int) {
    RESIZED.store(true, Ordering::SeqCst);
}

pub fn install_winch() -> Result<()> {
    let action = SigAction::new(SigHandler::Handler(on_winch), SaFlags::empty(), SigSet::empty());
    unsafe { signal::sigaction(Signal::SIGWINCH, &action) }?;
    Ok(())
}

static STYLE: LazyLock<String> = LazyLock::new(|| env::var("QUASI_STYLE").unwrap_or("dark".to_string()));

unsafe extern "C" {
    fn glamour_render(md: *const c_char, style: *const c_char, width: c_int) -> *mut c_char;
    fn glamour_free(p: *const c_char);
}

pub fn glamour(text: &str) -> String {
    let fmt = text.replace("\t", "    ");
    glamour_internal(&fmt).unwrap_or(fmt)
}

pub fn glamour_internal(text: &str) -> Result<String> {
    let md = CString::new(text)?;
    let style = CString::new(STYLE.clone())?;
    let cols = utils::size().0;

    unsafe {
        let ptr = glamour_render(md.as_ptr(), style.as_ptr(), cols as c_int);
        if ptr.is_null() {
            bail!("rendering error");
        }

        let out = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        glamour_free(ptr);

        Ok(out.trim_end().to_string())
    }
}

fn bat<'a>(input: Input<'a>) -> PrettyPrinter<'a> {
    let mut printer = PrettyPrinter::new();
    printer
        .input(input)
        .theme("base16")
        .tab_width(Some(4));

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
    wrap(s, (None, "\x1b[35m┃\x1b[0m "))
}

static ESC_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*m").unwrap());

pub fn wrap(s: &str, prefixes: (Option<&str>, &str)) -> String {
    let cont = prefixes.1;
    let start = prefixes.0.unwrap_or(cont);

    let width = ansi_width::ansi_width(start).max(ansi_width::ansi_width(cont));

    let fill = textwrap::fill(s, Options::new(utils::size().0 - 1 - width));

    let mut esc = String::new();
    let mut out = String::new();

    for (i, line) in fill.lines().enumerate() {
        let next = if i == 0 {
            format!("\x1b[0m{start}{esc}{line}")
        } else {
            format!("\n\x1b[0m{cont}{esc}{line}")
        };

        out += &next;

        let reset = next.rfind("\x1b[0m").map_or(0, |i| i + 4);
        esc = ESC_REGEX.find_iter(&next[reset..]).map(|m| m.as_str()).collect::<Vec<_>>().join("");
    }

    out += "\x1b[0m";
    out
}

pub fn wrap2(s: &str, prefixes: (Option<&str>, &str)) -> String {
    let cont = prefixes.1;
    let start = prefixes.0.unwrap_or(cont);

    let chars: Vec<char> = s.chars().collect();
    let mut iter = chars.iter().peekable();
    let mut out = Vec::new();

    let cols = utils::size().0 - 1;
    let mut cur = start.to_string();

    while let Some(ch) = iter.peek() {
        let new = format!("{cur}{ch}");
        let fits = ansi_width::ansi_width(&new) <= cols;

        if ch != &&'\n' && fits {
            cur = new;
        } else {
            out.push(cur);

            let last = out.last().unwrap();
            let reset = last.rfind("\x1b[0m").map_or(0, |i| i + 4);

            let e = ESC_REGEX.find_iter(&last[reset..]).map(|m| m.as_str()).collect::<Vec<_>>().join("");
            cur = format!("\x1b[0m{cont}{e}");
        }

        if ch == &&'\n' || fits {
            iter.next().unwrap();
        }
    }
    if !cur.is_empty() || chars.last().is_some_and(|c| c == &'\n') {
        out.push(cur);
    }

    out.join("\n")
}

pub fn rows(s: &str) -> usize {
    let cols = utils::size().0;
    s.split("\n").map(|l| ansi_width::ansi_width(l).max(1).div_ceil(cols)).sum()
}

pub fn thinking(full: &str) -> String {
    let wrapped = wrap(&format!("\x1b[2;3m{}\x1b[0m", full.trim()), (None, "  "));
    let lines: Vec<&str> = wrapped.split("\n").collect();

    let n = utils::size().1 / 3;
    let hidden = lines.len().saturating_sub(n);

    let mut shown = lines[hidden..]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();

    if hidden > 0 {
        shown.insert(0, format!(
            "  \x1b[1;2m{} more line{}...\x1b[0m",
            hidden,
            if hidden == 1 { "" } else { "s" },
        ));
    }

    shown.join("\n")
}

pub fn wrap_tool(s: &str) -> String {
    wrap(s, (Some("● "), "│ "))
}

fn check(s: &str) -> String {
    wrap(s, (Some("\x1b[32m󰄬\x1b[0m "), "  "))
}
fn cross(s: &str) -> String {
    wrap(s, (Some("\x1b[31m󰅖\x1b[0m "), "  "))
}

#[derive(Clone)]
pub struct Renderer {
    state: Arc<Mutex<State>>,
}

enum Block {
    MainPrompt { prompt: String, input: bool },
    Prompt { prefixes: (String, String), input: String },
    Message { status: bool, text: String },
    Text { text: String },
    Thinking { thinking: String },
    Tool { rendered: String },
    LazyTool { name: String, input: HashMap<String, Value> },
}
struct State {
    status: Option<String>,
    start: Instant,
    fresh: bool,
    last: String,
    queue: String,
    transcript: Vec<Block>,
    prompt: Option<Arc<Prompt>>,
    margin: bool,
    tools: HashMap<String, ToolRender>,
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
                status: None,
                start: Instant::now(),
                fresh: false,
                last: String::new(),
                queue: String::new(),
                transcript: Vec::new(),
                prompt: None,
                margin: false,
                tools: HashMap::new(),
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn set_tools(&mut self, tools: HashMap<String, ToolRender>) {
        self.state().tools = tools;
    }

    pub fn set_status(&self, status: Option<&str>) {
        let state = &mut *self.state();

        match (status.is_some(), state.status.is_some()) {
            (true, false) => {
                state.fresh = true;
            }
            (false, true) => {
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

    pub fn set_none_status(&self, status: &str) {
        if self.state().status.is_none() {
            self.set_status(Some(status));
        }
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

        if !state.fresh {
            let up = rows(&state.last[line_start..]);
            state.queue += &format!("\x1b[{up}A");
        }
        state.queue += "\r\x1b[J";
        state.fresh = false;

        state.queue += &format!("{tail}\n");
        state.last = full.to_string();
    }

    pub fn write_line(&self, s: &str) {
        self.state().queue += &format!("\r\x1b[J{s}\n");
    }

    pub fn write_check(&self, s: &str) {
        self.write_line(&check(s));
        self.state().transcript.push(Block::Message { status: true, text: s.to_string() });
    }

    pub fn write_cross(&self, s: &str) {
        self.write_line(&cross(s));
        self.state().transcript.push(Block::Message { status: false, text: s.to_string() });
    }

    pub fn render_tool(&self, name: &str, input: &HashMap<String, Value>) -> (String, bool) {
        let s = self.state().tools.get(name).and_then(|r| r(input.clone()).ok());
        self.tool(name, input, s)
    }

    fn tool(&self, name: &str, input: &HashMap<String, Value>, s: Option<String>) -> (String, bool) {
        s.map_or_else(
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
        )
    }

    pub fn flush(&self) {
        let state = &mut *self.state();

        print!("\x1b[?2026h{}\x1b[?2026l", state.queue);
        let _ = io::stdout().flush();

        state.queue.clear();
    }

    pub fn start(&self) {
        if self.state().transcript.is_empty() {
            self.write_line("");
        }
    }

    pub fn reset(&self) {
        if !self.state().transcript.is_empty() {
            self.write_line("");
        }
        self.flush();
    }

    pub fn tick(&self) {
        if self.state().last.is_empty() && RESIZED.swap(false, Ordering::SeqCst) {
            self.rerender();
        }

        if self.state().prompt.is_some() {
            return;
        }

        let empty = {
            let state = &mut *self.state();

            if let Some(status) = &state.status {
                let elapsed = state.start.elapsed();

                let line = format!(
                    "\x1b[35m{}\x1b[0m {status}... \x1b[2m({}s)\x1b[0m",
                    if (elapsed.as_millis() % 1000) / 500 == 1 { " " } else { "•" },
                    elapsed.as_secs(),
                );
                state.queue += &format!("\r\x1b[J{line}");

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

    pub fn prompt(
        &self,
        status: Option<&str>,
        placeholder: Option<&str>,
        prefixes: (&str, &str),
        cmds: &[(&str, Option<Vec<String>>)],
        allow_empty: bool,
        main: bool,
    ) -> PromptResp {
        self.flush();
        utils::flush_input();

        let prompt = Arc::new(Prompt::new(status, placeholder, prefixes, cmds, allow_empty));
        self.state().margin = main;
        self.state().prompt = Some(prompt.clone());

        let out = prompt.prompt();
        self.state().prompt = None;

        if !main {
            self.state().transcript.push(Block::Prompt {
                prefixes: (prefixes.0.to_string(), prefixes.1.to_string()),
                input: out.text.clone(),
            });
        }

        out
    }

    pub fn decision(&self, tool: &str) -> Decision {
        let first = format!("\x1b[31m{tool}?⟩\x1b[0m ");
        let cont = format!("\x1b[31m{}┃\x1b[0m ", " ".repeat(ansi_width::ansi_width(&first) - 2));

        loop {
            if let Ok(s) = self.prompt(None, Some("y/n/A/X/reason"), (first.as_str(), cont.as_str()), &[], false, false).into_res() {
                let ans = s.trim();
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

    pub fn push_prompt(&self, prompt: &str, input: bool) {
        self.state().transcript.push(Block::MainPrompt { prompt: prompt.to_string(), input });
    }

    pub fn push_block(&self, c: &Content) {
        let blk = match c {
            Content::Text { text, .. } => Block::Text { text: text.clone() },
            Content::Thinking { thinking, .. } => Block::Thinking { thinking: thinking.clone() },
            Content::ToolUse { name, input, .. } => Block::LazyTool { name: name.clone(), input: input.clone() },
            _ => return,
        };
        self.state().transcript.push(blk);
    }

    pub fn push_tool(&self, rendered: String) {
        self.state().transcript.push(Block::Tool { rendered });
    }

    pub fn rollback(&mut self) -> Result<()> {
        let last = self.state().transcript
            .iter()
            .rposition(|b| {
                matches!(b, Block::MainPrompt { input: true, .. })
            })
            .context("no last user prompt")?;

        self.state().transcript.truncate(last);
        self.rerender();

        Ok(())
    }

    pub fn rerender(&self) {
        let out = self.render_transcript();
        print!("\x1b[?2026h\x1b[0m\x1b[2J\x1b[3J\x1b[H{out}\x1b[?2026l");

        let margin = self.state().margin;
        let prompt = &self.state().prompt;

        if let Some(p) = prompt {
            if margin && !out.is_empty() {
                println!();
            }
            p.write_full();
        }
    }

    pub fn render_transcript(&self) -> String {
        let mut out = Vec::new();
        let state = &mut *self.state();

        if state.transcript.is_empty() {
            return String::new();
        }

        let mut lines = 0;
        let mut it = state.transcript.iter_mut().rev().peekable();

        while let Some(block) = it.next() {
            let margin = if matches!(it.peek(), Some(Block::MainPrompt { .. })) { "" } else { "\n" };

            let add = match block {
                Block::MainPrompt { prompt: p, .. } => {
                    let hl = handler::highlight(p);
                    format!("{margin}{}\n", prompt(&hl))
                }
                Block::Message { status, text } => {
                    if *status {
                        check(text)
                    } else {
                        cross(text)
                    }
                }
                Block::Prompt { prefixes, input } => {
                    wrap(input, (Some(&prefixes.0), &prefixes.1))
                }
                Block::Text { text, .. } => {
                    format!("{margin}{}", glamour(text))
                }
                Block::Thinking { thinking: t, .. } => {
                    format!("{margin}{}", thinking(t))
                }
                Block::Tool { rendered } => {
                    format!("{margin}{}", wrap_tool(rendered))
                }
                Block::LazyTool { name, input } => {
                    let s = state.tools.get(name).and_then(|r| r(input.clone()).ok());

                    let rendered = self.tool(name, input, s).0;
                    let wrapped = wrap_tool(&rendered);
                    *block = Block::Tool { rendered };

                    format!("{margin}{wrapped}")
                }
            };

            lines += add.lines().count();
            out.push(add);

            let limit = 250;
            if lines > limit {
                out.push(format!("\x1b[1m[cut off at {limit} lines...]\x1b[0m"));
                break;
            }
        }

        let s = out
            .iter()
            .rev()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
            .replace("\n", "\r\n");
        format!("{}\n", s.trim())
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
