use quasi::{handler, prompt, utils};
use quasi::agent::{self, Agent};
use quasi::render::{self, Renderer};

use std::{env, fs, process, thread};
use std::fs::{DirEntry, ReadDir};
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;

const TICK: Duration = Duration::from_millis(30);

fn main() -> Result<()> {
    let renderer = Renderer::new();

    ctrlc::set_handler(|| {
        agent::INTERRUPTED.store(true, Ordering::SeqCst);
        utils::abort_http();
    })?;

    if utils::check("glow") {
        render::HAS_GLOW.store(true, Ordering::SeqCst);
    }
    if utils::check("bat") {
        render::HAS_BAT.store(true, Ordering::SeqCst);
    }

    let r = renderer.clone();
    thread::spawn(move || {
        loop {
            r.tick();
            thread::sleep(TICK);
        }
    });

    let mut name = None;
    let mut incognito = false;

    for arg in env::args().skip(1) {
        match arg.as_str() {
            "-i" => incognito = true,
            "-c" if name.is_none() => {
                let session = fs::read_dir(utils::state_dir())
                    .ok()
                    .and_then(latest_session)
                    .unwrap_or_else(|| {
                        renderer.write_cross("could not read state dir");
                        renderer.flush();
                        process::exit(2);
                    });

                name = Some(session);
            }
            _ if name.is_none() => name = Some(arg),
            _ => {
                renderer.write_cross(&format!("unexpected argument \"{arg}\""));
                renderer.flush();
                process::exit(2);
            }
        }
    }

    let mut agent = if let Some(name) = name {
        Agent::load(renderer.clone(), &name)?
    } else {
        Agent::new(renderer.clone())?
    };
    agent.incognito = incognito;

    utils::set_echo(false);
    let mut first = agent.messages.is_empty();

    loop {
        renderer.reset();
        utils::flush_input();

        let mut icons = Vec::new();
        if agent::INTERRUPTED.load(Ordering::SeqCst) {
            icons.push("\x1b[31m\x1b[0m")
        }
        if agent.incognito {
            icons.push("");
        }
        if agent.yolo {
            icons.push("\x1b[33m\x1b[0m");
        }
        if agent.provider.fast() {
            icons.push("\x1b[34m󱐋\x1b[0m");
        }
        let status = icons.join(" ");

        let line = format!(
            "{}{}{} \x1b[1m{}\x1b[0m \x1b[2m({})\x1b[0m · \x1b[2m↑\x1b[0m{}{}{} \x1b[2m↓\x1b[0m{}",
            if status.is_empty() { String::new() } else { format!("{status} · ") },
            agent.save.as_ref().map_or(String::new(), |n| format!("{n} · ")),
            agent.provider.symbol(),
            agent.provider.models().into_iter().find(|(_, f)| f == &agent.model).unwrap().0,
            agent.thinking,
            render::tokens(agent.usage.input_tokens),
            if agent.usage.cache_creation_input_tokens > 0 {
                format!("/\x1b[2m↟\x1b[0m{}", render::tokens(agent.usage.cache_creation_input_tokens))
            } else {
                String::new()
            },
            if agent.usage.cache_read_input_tokens > 0 {
                format!("/\x1b[2m⟳\x1b[0m{}", render::tokens(agent.usage.cache_read_input_tokens))
            } else {
                String::new()
            },
            render::tokens(agent.usage.output_tokens),
        );

        let readline = prompt::prompt(
            Some(&line),
            first.then_some("prompt or command..."),
            ("\x1b[35m┃\x1b[0m ", "\x1b[35m┃\x1b[0m "),
            &agent.provider.cmds(),
            false,
        );
        first = false;

        match readline {
            Ok(prompt) => {
                if prompt.starts_with('#') {
                    continue;
                }

                let res = handler::handle(&prompt, &mut agent);
                if let Err(e) = res {
                    renderer.write_cross(&e.to_string());
                    renderer.set_status(None);
                }
            }
            Err(_) => break,
        }
    }

    utils::set_echo(true);

    Ok(())
}

fn latest_session(entries: ReadDir) -> Option<String> {
    entries
        .filter_map(|entry| {
            entry.as_ref().ok().and_then(entry_data)
        })
        .min_by_key(|(_, elapsed)| *elapsed)
        .map(|(name, _)| name)
}

fn entry_data(entry: &DirEntry) -> Option<(String, u64)> {
    let name = entry
        .file_name()
        .to_string_lossy()
        .strip_suffix(".json")
        .map(str::to_string);

    let time = entry
        .metadata()
        .and_then(|m| m.modified())
        .map(|m| m.elapsed().unwrap_or_default().as_secs())
        .ok();

    match (name, time) {
        (Some(n), Some(t)) => Some((n, t)),
        _ => None,
    }
}
