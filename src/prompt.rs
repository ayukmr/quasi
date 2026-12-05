use crate::{handler, render};

use std::io::{self, Write};

use anyhow::{Result, bail};
use nix::unistd;
use nix::sys::termios;
use unicode_segmentation::UnicodeSegmentation;

pub fn prompt(status: Option<&str>, starts: (&str, &str)) -> Result<String> {
    let orig = termios::tcgetattr(io::stdin())?;

    let mut cfg = orig.clone();
    termios::cfmakeraw(&mut cfg);
    termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, &cfg)?;

    let mut out = Vec::new();

    let mut byte = [0u8; 1];
    let mut esc: Option<String> = None;
    let mut paste = false;

    let mut cursor = 0;

    let mut full = String::new();
    let mut old = String::new();

    let mut frame = String::new();

    let mut completions: Option<(usize, Vec<String>)> = None;
    let mut cur_cmp = 0;

    print!("\x1b[6 q\x1b[?2004h");
    let _ = io::stdout().flush();
    write_full(&mut frame, &full, &mut old, cursor, status, starts);

    loop {
        if !frame.is_empty() {
            print!("\x1b[?2026h{frame}\x1b[?2026l");
            let _ = io::stdout().flush();
            frame.clear();
        }

        if unistd::read(io::stdin(), &mut byte).is_ok() {
            let b = byte[0];

            match b {
                b'\x1b' => esc = Some("\x1b".to_string()),
                b'\x04' if !paste => {
                    goto_end(&mut frame, &full, cursor, starts);
                    termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, &orig)?;
                    println!("\x1b[0 q\x1b[?2004l");
                    bail!("end");
                }
                b'\x0d' if !paste => {
                    if full.trim().is_empty() {
                        continue;
                    }

                    goto_end(&mut frame, &full, cursor, starts);
                    termios::tcsetattr(io::stdin(), termios::SetArg::TCSAFLUSH, &orig)?;
                    println!("\x1b[0 q\x1b[?2004l\n\r\x1b[J\x1b[A");

                    return Ok(full);
                }
                b'\x7f' if !paste => {
                    if cursor == 0 {
                        continue;
                    }

                    goto_end(&mut frame, &full, cursor, starts);

                    let (idx, grp) = full.grapheme_indices(true).nth(cursor - 1).unwrap();
                    let len = grp.len();
                    full.replace_range(idx..idx + len, "");
                    cursor -= 1;

                    write_full(&mut frame, &full, &mut old, cursor, status, starts);
                }
                b'\t' if !paste => {
                    complete(
                        true,
                        &mut completions,
                        &mut cur_cmp,
                        &mut frame,
                        &mut full,
                        &mut old,
                        &mut cursor,
                        status,
                        starts,
                    );
                },
                _ if b == b'\n' || b >= 0x20 => out.push(b),
                _ => {}
            }
            if b != b'\t' && esc.is_none() {
                completions = None;
                cur_cmp = 0;
            }

            if !out.is_empty() {
                match str::from_utf8(&out) {
                    Ok(s) => {
                        if let Some(ref mut e) = esc {
                            *e += s;
                        } else {
                            if !paste {
                                goto_end(&mut frame, &full, cursor, starts);
                            }

                            let idx = cursor_idx(&full, cursor);
                            full.insert_str(idx, s);
                            cursor += s.graphemes(true).count();

                            if !paste {
                                write_full(&mut frame, &full, &mut old, cursor, status, starts);
                            }
                        }
                        out.clear();
                    }
                    Err(e) => {
                        out.drain(..e.valid_up_to());
                        if let Some(n) = e.error_len() {
                            out.drain(..n);
                        }
                    }
                }
            }

            if let Some(ref e) = esc && let Some(prefix) = e.get(..2) {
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
                    continue;
                }

                match e.as_str() {
                    "\x1b[D" | "\x1b[C" => {
                        completions = None;
                        cur_cmp = 0;

                        let rows_full = if cursor == 0 {
                            1
                        } else {
                            cursor_pos(&full, cursor, starts).1
                        };

                        if e == "\x1b[D" {
                            cursor = cursor.saturating_sub(1);
                        } else if cursor < full.graphemes(true).count() {
                            cursor += 1;
                        }

                        move_cursor(&mut frame, &full, cursor, rows_full, starts);
                    }
                    "\x1b[Z" => {
                        complete(
                            false,
                            &mut completions,
                            &mut cur_cmp,
                            &mut frame,
                            &mut full,
                            &mut old,
                            &mut cursor,
                            status,
                            starts,
                        );
                    }
                    "\x1b[200~" => {
                        paste = true;
                        goto_end(&mut frame, &full, cursor, starts);
                    }
                    "\x1b[201~" => {
                        paste = false;
                        write_full(&mut frame, &full, &mut old, cursor, status, starts);
                    }
                    _ => {}
                }
                esc = None;
            }
        }
    }
}

fn cursor_idx(full: &str, cursor: usize) -> usize {
    full.grapheme_indices(true).nth(cursor).map(|(i, _)| i).unwrap_or(full.len())
}

fn cursor_pos(full: &str, cursor: usize, starts: (&str, &str)) -> (usize, usize) {
    let cols = render::size().0;

    let idx = cursor_idx(full, cursor);
    let indent = render::indent(&full[..idx], starts);

    let rows = render::rows(&indent);
    let pos = ansi_width::ansi_width(indent.split("\n").last().unwrap()) % cols;

    (pos, rows)
}

fn move_cursor(frame: &mut String, full: &str, cursor: usize, rows_full: usize, starts: (&str, &str)) {
    let (pos, rows) = if cursor == 0 {
        (ansi_width::ansi_width(starts.0), 1)
    } else {
        cursor_pos(full, cursor, starts)
    };

    let v = rows_full as isize - rows as isize;
    if v > 0 {
        *frame += &format!("\x1b[{}A", v);
    } else if v < 0 {
        *frame += &format!("\x1b[{}B", -v);
    }

    *frame += "\r";
    if pos > 0 {
        *frame += &format!("\x1b[{pos}C");
    }
}

fn write_full(
    frame: &mut String,
    full: &str,
    old: &mut String,
    cursor: usize,
    status: Option<&str>,
    starts: (&str, &str),
) {
    let hl = handler::highlight(full);
    let indent = if hl.is_empty() {
        starts.0.to_string()
    } else {
        render::indent(&hl, starts)
    };
    let rows_full = render::rows(&indent);

    let new = indent.replace("\n", "\n\r");

    let start = old.chars()
        .zip(new.chars())
        .take_while(|(o, n)| o == n)
        .map(|(c, _)| c.len_utf8())
        .sum();

    let line_start = new[..start].rfind("\n").map_or(0, |n| n + 1);
    let tail = &new[line_start..];

    let up = render::rows(&old[line_start..]) - 1;

    *frame += &format!(
        "{}\r\x1b[J{tail}{}",
        if up > 0 { format!("\x1b[{up}A") } else { "".to_string() },
        if let Some(s) = status { format!("\n\r{s}\x1b[{}A", render::rows(s)) } else { "".to_string() },
    );
    *old = new;

    move_cursor(frame, full, cursor, rows_full, starts);
}

fn goto_end(frame: &mut String, full: &str, cursor: usize, starts: (&str, &str)) {
    let old = render::rows(&render::indent(full, starts));
    let now = cursor_pos(full, cursor, starts).1;
    let down = old - now;

    if down > 0 {
        *frame += &format!("\x1b[{down}B\r");
    }
}

fn complete(
    forward: bool,
    completions: &mut Option<(usize, Vec<String>)>,
    cur_cmp: &mut usize,
    frame: &mut String,
    full: &mut String,
    old: &mut String,
    cursor: &mut usize,
    status: Option<&str>,
    starts: (&str, &str),
) {
    goto_end(frame, full, *cursor, starts);

    let mut extra = String::new();

    if let Some((idx, ref cmps)) = *completions {
        let fwd = (*cur_cmp + 1) % cmps.len();
        let bck = (*cur_cmp + cmps.len() - 1) % cmps.len();

        let last = &cmps[*cur_cmp];

        *cur_cmp = if forward { fwd } else { bck };
        let cmp = &cmps[*cur_cmp];

        full.replace_range(idx..idx + last.len(), cmp);
        *cursor = idx + cmp.len();

        extra = format!(" · ({}/{})", *cur_cmp + 1, cmps.len());
    } else {
        let cidx = cursor_idx(full, *cursor);
        *completions = handler::complete(full, cidx);

        if let Some((idx, ref cmps)) = *completions {
            if !cmps.is_empty() {
                let cmp = &cmps[*cur_cmp];
                full.replace_range(idx..cidx, cmp);

                *cur_cmp = 0;
                *cursor = idx + cmp.len();

                extra = format!(" · ({}/{})", *cur_cmp + 1, cmps.len());
            }
            if cmps.is_empty() || cmps.len() == 1 {
                *completions = None;
            }
        }
    }

    write_full(
        frame,
        full,
        old,
        *cursor,
        status.map(|s| format!("{s}{extra}")).as_deref(),
        starts,
    );
}
