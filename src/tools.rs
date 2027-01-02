use crate::{agent, render, sse, utils};
use crate::sse::{Content, FileSource, StrContent};
use crate::render::Renderer;

use std::{fs, thread};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::{Context, Error, Result, anyhow, bail};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use infer::MatcherType;
use mlua::{Function, Lua, LuaSerdeExt, Table};
use nix::sys::signal::{self, Signal};
use nix::unistd::Pid;
use serde_json::{Map, Value, json};

pub type ToolCall = Box<dyn Fn(HashMap<String, Value>) -> Result<Vec<Content>>>;
pub type ToolRender = Box<dyn Fn(HashMap<String, Value>) -> Result<String> + Send>;

pub struct Tool {
    pub name: String,
    pub description: String,
    pub params: Vec<(String, String, String)>,
    pub required: Vec<String>,
    pub strict: bool,
    pub dangerous: bool,
    pub call: ToolCall,
}

impl Tool {
    pub fn create(
        name: &str,
        description: &str,
        params: Vec<(&str, &str, &str)>,
        required: Vec<&str>,
        dangerous: bool,
        call: ToolCall,
    ) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            params: params.into_iter().map(|p| (p.0.to_string(), p.1.to_string(), p.2.to_string())).collect(),
            required: required.into_iter().map(str::to_string).collect(),
            strict: true,
            dangerous,
            call,
        }
    }

    pub fn to_json(&self) -> Value {
        let props = self.params
            .iter()
            .map(|(name, ty, desc)| {
                let schema = json!({ "type": ty, "description": desc });

                let v = if !self.strict || self.required.iter().any(|n| n == name) {
                    schema
                } else {
                    json!({ "anyOf": [schema, { "type": "null" }] })
                };

                (name.to_string(), v)
            })
            .collect::<Map<String, Value>>();

        let required: Vec<&String> = if self.strict {
            props.keys().collect()
        } else {
            self.required.iter().collect()
        };

        let mut schema = json!({
            "type": "object",
            "properties": props,
            "required": required,
        });
        let mut tool = json!({
            "name": self.name,
            "description": self.description,
            "eager_input_streaming": true,
        });

        if self.strict {
            schema["additionalProperties"] = json!(false);
            tool["strict"] = json!(true);
        }
        tool["input_schema"] = schema;

        tool
    }
}

fn lua_err(e: mlua::Error) -> Error {
    anyhow!("{e}")
}

fn key_err(key: &str) -> impl Fn(mlua::Error) -> Error {
    move |_| { anyhow!("`{key}` invalid or omitted") }
}

pub fn tools(renderer: Renderer) -> Result<(Vec<Tool>, HashMap<String, ToolRender>)> {
    let mut tools = vec![
        Tool::create(
            "read",
            "Read the contents of a text/image/PDF file. For text files, defaults to first 2000 lines. For image/PDF files, reads the entire file. Use offset/limit for large files.",
            vec![
                ("path", "string", "Path to the file to read (relative or absolute)"),
                ("offset", "integer", "Line number to start reading from (1-indexed). Not handled for images and PDFs"),
                ("limit", "integer", "Maximum number of lines to read. Not handled for images and PDFs"),
            ],
            vec!["path"],
            false,
            Box::new(read),
        ),
        Tool::create(
            "write",
            "Write content to a file. Creates the file if it doesn't exist, overwrites if it does. Automatically creates parent directories.",
            vec![
                ("path", "string", "Path to the file to write (relative or absolute)"),
                ("content", "string", "Content to write to the file"),
            ],
            vec!["path", "content"],
            true,
            Box::new(write),
        ),
        Tool::create(
            "edit",
            "Edit a file by replacing exact text. The oldText must match exactly (including whitespace).",
            vec![
                ("path", "string", "Path to the file to edit (relative or absolute)"),
                ("old_text", "string", "Exact text to find and replace (must match exactly)"),
                ("new_text", "string", "New text to replace the old text with"),
            ],
            vec!["path", "old_text", "new_text"],
            true,
            Box::new(edit),
        ),
        Tool::create(
            "bash",
            "Execute a read-only bash command. Read-only sandbox, any file write fails with 'Operation not permitted'. Defaults to a 5 second timeout. Returns stdout, stderr, and status code.",
            vec![
                ("command", "string", "Bash command to execute"),
                ("timeout", "integer", "Timeout for the bash command"),
            ],
            vec!["command"],
            false,
            Box::new(bash),
        ),
        Tool::create(
            "bash_unsafe",
            "Execute a bash command that needs write access. Use only for commands with side effects: builds, installs, chmod, mv, mkdir. Never use to directly create or change file contents in any way, use edit/write instead. Defaults to a 5 second timeout. Returns stdout, stderr, and status code.",
            vec![
                ("command", "string", "Bash command to execute"),
                ("timeout", "integer", "Timeout for the bash command"),
            ],
            vec!["command"],
            true,
            Box::new(bash_unsafe),
        ),
    ];

    let mut renders: HashMap<String, ToolRender> = HashMap::new();

    renders.insert("read".to_string(), Box::new(render_read));
    renders.insert("write".to_string(), Box::new(render_write));
    renders.insert("edit".to_string(), Box::new(render_edit));
    renders.insert("bash".to_string(), Box::new(render_bash));
    renders.insert("bash_unsafe".to_string(), Box::new(render_bash_unsafe));

    if let Ok(entries) = fs::read_dir(utils::tools_dir()) {
        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };

            let path = entry.path();
            if path.extension().is_none_or(|e| e != "lua") {
                continue;
            }

            let res = (|| -> Result<()> {
                let lua = Lua::new();
                lua.load(path.as_path()).exec().map_err(lua_err)?;

                let globals = lua.globals();

                let name: String = globals.get("name").map_err(key_err("name"))?;
                if tools.iter().any(|t| t.name == name) {
                    bail!("\"{name}\" tool already exists");
                }

                let description: String = format!(
                    "{} (Lua tool from {})",
                    globals.get::<String>("description").map_err(key_err("description"))?,
                    path.to_str().unwrap(),
                );

                let params = globals
                    .get::<Table>("params")
                    .and_then(|t| {
                        t.sequence_values::<Table>()
                            .map(|row| {
                                let r = row?;
                                Ok((r.get(1)?, r.get(2)?, r.get(3)?))
                            })
                            .collect()
                    })
                    .map_err(key_err("params"))?;

                let required: Vec<String> = globals.get("required").map_err(key_err("required"))?;
                let dangerous: bool = globals.get("dangerous").map_err(key_err("dangerous"))?;

                let call: Function = globals.get("call").map_err(key_err("call"))?;
                let render: Function = globals.get("render").map_err(key_err("render"))?;

                let lua_c = lua.clone();
                let call_box = Box::new(move |args| {
                    let arg = lua_c.to_value(&args).map_err(lua_err)?;

                    let out = call.call(arg).map_err(lua_err)?;
                    match lua_c.from_value(out).map_err(lua_err)? {
                        StrContent::Str(s) => Ok(sse::text(s)),
                        StrContent::Content(c) => Ok(c),
                    }
                });

                let lua_r = lua.clone();
                let render_box = Box::new(move |args| {
                    let arg = lua_r.to_value(&args).map_err(lua_err)?;
                    render.call(arg).map_err(lua_err)
                });

                tools.push(
                    Tool {
                        name: name.clone(),
                        description,
                        params,
                        required,
                        strict: false,
                        dangerous,
                        call: call_box,
                    }
                );
                renders.insert(name, render_box);

                Ok(())
            })();

            if let Err(e) = res {
                renderer.write_cross(&format!("loading {} failed: \"{e}\"", utils::compact_tilde(&path)));
            }
        }
    }

    Ok((tools, renders))
}

fn str_arg(args: &HashMap<String, Value>, key: &str) -> Result<String> {
    args
        .get(key)
        .context(format!("{key}: omitted"))?
        .as_str()
        .map(str::to_string)
        .context(format!("{key}: wrong type"))
}

fn u64_opt_arg(args: &HashMap<String, Value>, key: &str) -> Result<Option<u64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).context(format!("{key}: wrong type")),
    }
}

fn read(args: HashMap<String, Value>) -> Result<Vec<Content>> {
    let path = utils::expand_tilde(&str_arg(&args, "path")?);
    let offset = u64_opt_arg(&args, "offset")?;
    let limit = u64_opt_arg(&args, "limit")?;

    let content = fs::read(path)?;

    let media = infer::get(&content).and_then(|t| match (t.matcher_type(), t.mime_type()) {
        (MatcherType::Image, m) => Some(("image", m)),
        (MatcherType::Archive, m @ "application/pdf") => Some(("document", m)),
        _ => None,
    });

    if let Some((ty, mime)) = media {
        let source = FileSource {
            kind: "base64".to_string(),
            media_type: mime.to_string(),
            data: BASE64_STANDARD.encode(content),
        };

        Ok(vec![
            if ty == "image" {
                Content::Image { source }
            } else {
                Content::Document { source }
            }
        ])
    } else {
        let offset = offset.unwrap_or(1) as usize;
        let limit = limit.unwrap_or(2000) as usize;
        let content = String::from_utf8_lossy(&content);

        if offset == 0 {
            bail!("offset: 0 is invalid, use 1 for start")
        }

        let all: Vec<&str> = content.lines().collect();
        let total = all.len();

        if total == 0 {
            bail!("path: file is empty");
        }
        if offset > total {
            bail!("offset: {offset} is past total lines {total}");
        }

        let out: Vec<&str> = all.into_iter().skip(offset.saturating_sub(1)).take(limit).collect();
        let end = offset + out.len() - 1;

        Ok(sse::text(format!("{}\n[lines {offset}-{end} of {total}]", out.join("\n"))))
    }
}

fn render_read(args: HashMap<String, Value>) -> Result<String> {
    let path = utils::expand_tilde(&str_arg(&args, "path")?);
    let offset = u64_opt_arg(&args, "offset")?;
    let limit = u64_opt_arg(&args, "limit")?;

    Ok(format!(
        "\x1b[1mreading\x1b[0m \x1b[36m{}\x1b[0m{}{}",
        path.to_string_lossy(),
        offset.map_or(String::new(), |o| format!(" @ {o}")),
        limit.map_or(String::new(), |l| format!(" (limit: {l})")),
    ))
}

fn write(args: HashMap<String, Value>) -> Result<Vec<Content>> {
    let path = utils::expand_tilde(&str_arg(&args, "path")?);
    let content = str_arg(&args, "content")?;

    fs::create_dir_all(PathBuf::from(&path).parent().unwrap())?;
    fs::write(&path, content)?;

    Ok(sse::text(format!("successfully wrote to {}", path.to_string_lossy())))
}

fn render_write(args: HashMap<String, Value>) -> Result<String> {
    let path = utils::expand_tilde(&str_arg(&args, "path")?);
    let content = str_arg(&args, "content")?;

    let syn = render::bat_file(&content, &path.to_string_lossy());

    Ok(format!("\x1b[1mwriting\x1b[0m \x1b[36m{}\x1b[0m\n{}", path.to_string_lossy(), syn))
}

fn edit(args: HashMap<String, Value>) -> Result<Vec<Content>> {
    let path = utils::expand_tilde(&str_arg(&args, "path")?);
    let old = str_arg(&args, "old_text")?;
    let new = str_arg(&args, "new_text")?;

    let content = fs::read_to_string(&path)?;
    let matches = content.matches(&old).take(2).count();

    if matches == 0 {
        bail!("old_text: text does not exist in file");
    } else if matches > 1 {
        bail!("old_text: text occurs more than once in file");
    }

    let replaced = content.replacen(&old, &new, 1);
    fs::write(&path, replaced)?;

    Ok(sse::text(format!("successfully replaced text in {}", path.to_string_lossy())))
}

fn render_edit(args: HashMap<String, Value>) -> Result<String> {
    let path = utils::expand_tilde(&str_arg(&args, "path")?);
    let old = str_arg(&args, "old_text")?;
    let new = str_arg(&args, "new_text")?;

    let read = fs::read_to_string(&path);

    let (prefix, suffix) = if let Ok(ref content) = read && let Some(start) = content.find(&old) {
        let end = start + old.len();

        let lines_start = content[..start].rfind('\n').map_or(0, |i| i + 1);
        let lines_end = content[end..].find('\n').map_or(content.len(), |i| end + i);

        let prefix = &content[lines_start..start];
        let suffix = &content[end..lines_end];

        (prefix, suffix)
    } else {
        ("", "")
    };

    let min_indent = [format!("{prefix}{old}").as_str(), format!("{prefix}{new}").as_str()]
        .into_iter()
        .flat_map(str::lines)
        .filter(|l| !l.trim_start().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);

    let diff_old = format_diff(prefix, suffix, &old, min_indent, "56;43;44", "31");
    let diff_new = format_diff(prefix, suffix, &new, min_indent, "49;57;43", "32");

    Ok(format!("\x1b[1mediting\x1b[0m \x1b[36m{}\x1b[0m\n{diff_old}\n{diff_new}", path.to_string_lossy()))
}

fn format_diff(prefix: &str, suffix: &str, mid: &str, min_indent: usize, bg: &str, hl: &str) -> String {
    let segments: Vec<&str> = mid.split('\n').collect();
    let last = segments.len().saturating_sub(1);

    segments
        .into_iter()
        .enumerate()
        .map(|(i, seg)| {
            let mut s = format!("\x1b[48;2;{bg}m");

            if i == 0 {
                s += prefix.get(min_indent..).unwrap_or("");
            }
            s += &format!("\x1b[{hl}m{}\x1b[39m", seg.get(min_indent..).unwrap_or(""));
            if i == last {
                s += suffix;
            }
            s += "\x1b[K\x1b[0m\x1b[999C\x1b[K";

            s
        })
        .collect::<Vec<_>>()
        .join("\n")
        .replace("\t", "    ")
}

enum Stream { Out, Err }

fn bash_helper(child: &mut Child, timeout: u64) -> Result<Vec<Content>> {
    let (tx, rx) = mpsc::channel();

    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();

    let t = tx.clone();
    thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if t.send((Stream::Out, line)).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            if tx.send((Stream::Err, line)).is_err() {
                break;
            }
        }
    });

    let mut out = String::new();
    let mut err = String::new();

    let deadline = Instant::now() + Duration::from_secs(timeout);
    loop {
        if agent::INTERRUPTED.load(Ordering::SeqCst) {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }

        match rx.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok((stream, line)) => {
                let s = format!("{line}\n");
                match stream {
                    Stream::Out => out += &s,
                    Stream::Err => err += &s,
                }
            },
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(rx);

    let status = match child.try_wait()? {
        Some(status) => {
            status
                .code()
                .map_or(
                    "exited with no status code (potentially a user ^C)".to_string(),
                    |c| format!("exited with status code: {c}"),
                )
        }
        None => {
            let pgid = Pid::from_raw(child.id() as i32);
            let _ = signal::killpg(pgid, Signal::SIGKILL);
            child
                .wait()?
                .code()
                .map_or(
                    "timed out with no status code".to_string(),
                    |c| format!("timed out with status code: {c}")
                )
        }
    };

    Ok(sse::text(format!("stdout: {out}\nstderr: {err}\n{status}")))
}

const SANDBOX: &str = r#"(version 1)
(allow default)

(deny file-write*)

(allow file-write-data
  (literal "/dev/null")
  (literal "/dev/zero")
  (literal "/dev/dtracehelper")
  (regex #"^/dev/tty")
  (regex #"^/dev/fd/"))"#;

fn bash(args: HashMap<String, Value>) -> Result<Vec<Content>> {
    let command = str_arg(&args, "command")?;
    let timeout = u64_opt_arg(&args, "timeout")?.unwrap_or(5);

    let mut child = Command::new("sandbox-exec")
        .args(["-p", SANDBOX])
        .args(["bash", "-c", &command])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    bash_helper(&mut child, timeout)
}

fn render_bash(args: HashMap<String, Value>) -> Result<String> {
    let command = str_arg(&args, "command")?;
    let timeout = u64_opt_arg(&args, "timeout")?.unwrap_or(5);
    let out = render::bat_lang(&command, "bash");

    Ok(format!("\x1b[1m$\x1b[0m {out} \x1b[2m({timeout}s)\x1b[0m"))
}

fn bash_unsafe(args: HashMap<String, Value>) -> Result<Vec<Content>> {
    let command = str_arg(&args, "command")?;
    let timeout = u64_opt_arg(&args, "timeout")?.unwrap_or(5);

    let mut child = Command::new("bash")
        .args(["-c", &command])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    bash_helper(&mut child, timeout)
}

fn render_bash_unsafe(args: HashMap<String, Value>) -> Result<String> {
    let command = str_arg(&args, "command")?;
    let timeout = u64_opt_arg(&args, "timeout")?.unwrap_or(5);
    let out = render::bat_lang(&command, "bash");

    Ok(format!("\x1b[1;31m$\x1b[0m {out} \x1b[2m({timeout}s)\x1b[0m"))
}
