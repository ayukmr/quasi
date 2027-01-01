use crate::{handler, render, utils};

use std::io::{self, Write};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Result, anyhow};
use nix::unistd;
use nix::sys::termios::{self, Termios};
use unicode_segmentation::UnicodeSegmentation;

pub struct Prompt {
    state: Mutex<State>,
}

pub struct PromptResp {
    pub text: String,
    pub kind: PromptKind,
}
pub enum PromptKind {
    Enter,
    CtrlD,
}
impl PromptResp {
    pub fn into_res(self) -> Result<String> {
        match self.kind {
            PromptKind::Enter => Ok(self.text),
            PromptKind::CtrlD => Err(anyhow!("prompt cancelled by ^D")),
        }
    }
}

struct State {
    status: Option<String>,
    placeholder: Option<String>,
    prefixes: (String, String),
    cmds: Vec<(String, Option<Vec<String>>)>,
    allow_empty: bool,

    out: Vec<u8>,
    esc: Option<String>,
    paste: bool,

    cursor: usize,
    full: String,
    old: String,
    frame: String,
    completions: Option<(usize, Vec<String>)>,
    cur_cmp: usize,
}

impl Prompt {
    pub fn new(
        status: Option<&str>,
        placeholder: Option<&str>,
        prefixes: (&str, &str),
        cmds: &[(&str, Option<Vec<String>>)],
        allow_empty: bool,
    ) -> Self {
        let status = status.map(str::to_string);
        let placeholder = placeholder.map(str::to_string);
        let prefixes = (prefixes.0.to_string(), prefixes.1.to_string());
        let cmds = cmds
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();

        Self {
            state: Mutex::new(State {
                status,
                placeholder,
                prefixes,
                cmds,
                allow_empty,

                out: Vec::new(),
                esc: None,
                paste: false,

                cursor: 0,
                full: String::new(),
                old: String::new(),
                frame: String::new(),
                completions: None,
                cur_cmp: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn prompt(&self) -> PromptResp {
        let orig = termios::tcgetattr(io::stdin()).unwrap();

        let mut cfg = orig.clone();
        termios::cfmakeraw(&mut cfg);
        termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, &cfg).unwrap();

        print!("\x1b[?25h\x1b[6 q\x1b[?2004h");
        let _ = io::stdout().flush();
        self.state().write_full(false);

        let mut byte = [0u8; 1];

        loop {
            self.state().flush();

            if unistd::read(io::stdin(), &mut byte).is_ok() {
                let b = byte[0];

                match self.state().handle_byte(b, &orig) {
                    None => {}
                    Some(out) => return out,
                }
            }
        }
    }

    pub fn write_full(&self) {
        self.state().write_full(false);
        self.state().flush();
    }
}

impl State {
    fn handle_byte(&mut self, byte: u8, orig: &Termios) -> Option<PromptResp> {
        match byte {
            b'\x1b' => self.esc = Some("\x1b".to_string()),
            b'\x03' if !self.paste => {
                self.goto_end();

                self.full.clear();
                self.cursor = 0;

                self.write_full(false);
            }
            b'\x04' if !self.paste => {
                self.finish(false, orig);
                return Some(PromptResp { text: self.full.clone(), kind: PromptKind::CtrlD });
            }
            b'\x0d' if !self.paste => {
                if !self.allow_empty && self.full.trim().is_empty() {
                    return None;
                }

                self.finish(true, orig);
                return Some(PromptResp { text: self.full.clone(), kind: PromptKind::Enter });
            }
            b'\x7f' if !self.paste => {
                if self.cursor == 0 {
                    return None;
                }

                self.goto_end();

                let (idx, grp) = self.full.grapheme_indices(true).nth(self.cursor - 1).unwrap();
                let len = grp.len();
                self.full.replace_range(idx..idx + len, "");
                self.cursor -= 1;

                self.write_full(false);
            }
            b'\t' if !self.paste => self.complete(true),
            b'\x01' | b'\x05' if !self.paste => {
                self.completions = None;
                self.cur_cmp = 0;

                let rows_full = self.cursor_pos().1;
                let len = self.full.graphemes(true).count();

                match byte {
                    b'\x01' => self.cursor = 0,
                    b'\x05' => self.cursor = len,
                    _ => {}
                }

                self.move_cursor(rows_full);
            }
            _ if byte == b'\n' || byte >= 0x20 => self.out.push(byte),
            _ => {}
        }
        if byte != b'\t' && self.esc.is_none() {
            self.completions = None;
            self.cur_cmp = 0;
        }

        if !self.out.is_empty() {
            match str::from_utf8(&self.out.clone()) {
                Ok(s) => {
                    if let Some(ref mut esc) = self.esc {
                        *esc += s;
                    } else {
                        if !self.paste {
                            self.goto_end();
                        }

                        let before = self.full.graphemes(true).count();

                        let idx = self.cursor_idx();
                        self.full.insert_str(idx, s);
                        let after = self.full.graphemes(true).count();

                        self.cursor += after - before;

                        if !self.paste {
                            self.write_full(false);
                        }
                    }
                    self.out.clear();
                }
                Err(e) => {
                    self.out.drain(..e.valid_up_to());
                    if let Some(n) = e.error_len() {
                        self.out.drain(..n);
                    }
                }
            }
        }

        if let Some(ref e) = self.esc && let Some(prefix) = e.get(..2) {
            let end = e.len() > 2 && match prefix {
                "\x1b[" => {
                    ('\x40'..='\x7e').contains(&e.chars().last().unwrap())
                }
                "\x1b]" | "\x1bP" | "\x1bX" | "\x1b^" | "\x1b_" => {
                    let last = e.len() - 1;
                    &e[last..] == "\x07" || &e[last - 1..] == "\x1b\x5c"
                }
                _ => true,
            };

            if !end {
                return None;
            }

            match e.as_str() {
                "\x1b[D" | "\x1b[C" => {
                    self.completions = None;
                    self.cur_cmp = 0;

                    let rows_full = self.cursor_pos().1;
                    let len = self.full.graphemes(true).count();

                    match e.as_str() {
                        "\x1b[D" if self.cursor > 0 => self.cursor -= 1,
                        "\x1b[C" if self.cursor < len => self.cursor += 1,
                        _ => {}
                    }

                    self.move_cursor(rows_full);
                }
                "\x1b[Z" => {
                    self.complete(false);
                }
                "\x1b[200~" => {
                    self.paste = true;
                    self.goto_end();
                }
                "\x1b[201~" => {
                    self.paste = false;
                    self.write_full(false);
                }
                _ => {}
            }
            self.esc = None;
        }

        None
    }

    fn flush(&mut self) {
        if !self.frame.is_empty() {
            print!("\x1b[?2026h{}\x1b[?2026l", self.frame);
            let _ = io::stdout().flush();
            self.frame.clear();
        }
    }

    fn cursor_idx(&self) -> usize {
        self.full
            .grapheme_indices(true)
            .nth(self.cursor)
            .map(|(i, _)| i)
            .unwrap_or(self.full.len())
    }

    fn cursor_pos(&self) -> (usize, usize) {
        let cols = utils::size().0;

        let idx = self.cursor_idx();
        let indent = render::wrap2(&self.full[..idx], (Some(&self.prefixes.0), &self.prefixes.1));

        let rows = render::rows(&indent);
        let pos = ansi_width::ansi_width(indent.split("\n").last().unwrap()) % cols;

        (pos, rows)
    }

    fn move_cursor(&mut self, rows_full: usize) {
        let (pos, rows) = if self.cursor == 0 {
            (ansi_width::ansi_width(&self.prefixes.0), 1)
        } else {
            self.cursor_pos()
        };

        let v = rows_full as isize - rows as isize;
        if v > 0 {
            self.frame += &format!("\x1b[{}A", v);
        } else if v < 0 {
            self.frame += &format!("\x1b[{}B", -v);
        }

        self.frame += "\r";
        if pos > 0 {
            self.frame += &format!("\x1b[{pos}C");
        }
    }

    fn write_full(&mut self, finish: bool) {
        let hl = handler::highlight(&self.full);

        let indent = if hl.is_empty() {
            self.prefixes.0.to_string()
        } else {
            if finish {
                render::wrap(&hl, (Some(&self.prefixes.0), &self.prefixes.1))
            } else {
                render::wrap2(&hl, (Some(&self.prefixes.0), &self.prefixes.1))
            }
        };
        let rows_full = render::rows(&indent);

        let new = indent.replace("\n", "\n\r");

        let start = self.old.chars()
            .zip(new.chars())
            .take_while(|(o, n)| o == n)
            .map(|(c, _)| c.len_utf8())
            .sum();

        let line_start = new[..start].rfind("\n").map_or(0, |n| n + 1);
        let tail = &new[line_start..];

        let up = render::rows(&self.old[line_start..]) - 1;

        let placeholder = if self.full.is_empty() {
            self.placeholder.as_ref().map_or(String::new(), |p| {
                let up = render::rows(p) - 1;
                format!("\x1b[2;3m{p}\x1b[0m{}", if up > 0 { format!("\x1b[{up}A") } else { String::new() })
            })
        } else {
            String::new()
        };

        self.frame += &format!(
            "{}\r\x1b[J{tail}{}{}",
            if up > 0 { format!("\x1b[{up}A") } else { String::new() },
            placeholder,
            self.status.as_ref().map_or(String::new(), |s| format!("\n\r{s}\x1b[{}A", render::rows(s))),
        );
        self.old = new;

        if !finish {
            self.move_cursor(rows_full);
        }
    }

    fn goto_end(&mut self) {
        let old = render::rows(&render::wrap2(&self.full, (Some(&self.prefixes.0), &self.prefixes.1)));
        let now = self.cursor_pos().1;
        let down = old - now;

        if down > 0 {
            self.frame += &format!("\x1b[{down}B\r");
        }
    }

    fn finish(&mut self, erase: bool, orig: &Termios) {
        self.goto_end();
        self.write_full(true);

        if let Some(ref s) = self.status {
            if erase {
                self.frame += "\n\r\x1b[J\x1b[A";
            } else {
                self.frame += &"\n".repeat(render::rows(s));
            }
        }

        let _ = termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, orig);

        self.frame += "\x1b[?25l\x1b[?2004l\n";
        self.flush();
    }

    fn complete(&mut self, forward: bool) {
        self.goto_end();

        let mut extra = String::new();

        if let Some((idx, ref cmps)) = self.completions {
            let fwd = (self.cur_cmp + 1) % cmps.len();
            let bck = (self.cur_cmp + cmps.len() - 1) % cmps.len();

            let last = &cmps[self.cur_cmp];

            self.cur_cmp = if forward { fwd } else { bck };
            let cmp = &cmps[self.cur_cmp];

            self.full.replace_range(idx..idx + last.len(), cmp);
            self.cursor = idx + cmp.graphemes(true).count();

            extra = format!(" · ({}/{})", self.cur_cmp + 1, cmps.len());
        } else {
            let cidx = self.cursor_idx();
            let cs: Vec<(&str, Option<Vec<&str>>)> = self.cmds
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_ref().map(|x| x.iter().map(String::as_str).collect())))
                .collect();

            self.completions = handler::complete(&self.full, cidx, &cs);

            if let Some((idx, ref cmps)) = self.completions {
                if !cmps.is_empty() {
                    let cmp = &cmps[self.cur_cmp];
                    self.full.replace_range(idx..cidx, cmp);

                    self.cur_cmp = 0;
                    self.cursor = idx + cmp.graphemes(true).count();

                    extra = format!(" · ({}/{})", self.cur_cmp + 1, cmps.len());
                }
                if cmps.is_empty() || cmps.len() == 1 {
                    self.completions = None;
                }
            }
        }

        let old = self.status.clone();
        self.status = old.as_ref().map(|s| format!("{s}{extra}"));
        self.write_full(false);
        self.status = old;
    }
}
