use crate::{agent, handler, render, tools, utils};
use crate::prompt::{PromptKind, PromptResp};
use crate::agent::Agent;
use crate::render::Renderer;

use std::{env, fs};
use std::fs::{DirEntry, ReadDir};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, bail};

pub fn run(mut renderer: Renderer) -> Result<()> {
    agent::install_sigint()?;
    render::install_winch()?;

    let (tools, renders) = tools::tools(renderer.clone())?;
    renderer.set_tools(renders);

    let mut name = None;
    let mut incognito = false;

    for arg in env::args().skip(1) {
        match arg.as_str() {
            "-i" => incognito = true,
            "-c" if name.is_none() => {
                let session = fs::read_dir(utils::state_dir())
                    .ok()
                    .and_then(latest_session)
                    .context("could not read state dir")?;

                name = Some(session);
            }
            _ if name.is_none() => name = Some(arg),
            _ => bail!("unexpected argument \"{arg}\""),
        }
    }

    let mut agent = if let Some(name) = name {
        Agent::load(&name, renderer.clone(), tools)?
    } else {
        Agent::new(renderer.clone(), tools)?
    };
    agent.incognito = incognito;

    utils::set_echo(false);
    let mut first = agent.messages.is_empty();

    renderer.start();

    loop {
        renderer.reset();
        utils::flush_input();

        let line = prompt_line(&agent);

        agent::INTERRUPTED.store(false, Ordering::SeqCst);

        let readline = renderer.prompt(
            Some(&line),
            first.then_some("prompt or command..."),
            ("\x1b[35m┃\x1b[0m ", "\x1b[35m┃\x1b[0m "),
            &agent.provider.cmds(),
            false,
            true,
        );
        first = false;

        let PromptResp { text, kind } = readline;

        match kind {
            PromptKind::Enter => {
                if text.starts_with('#') {
                    continue;
                }

                let res = handler::handle(&text, &mut agent);
                if let Err(e) = res {
                    renderer.write_cross(&e.to_string());
                }
            }
            PromptKind::CtrlD => break,
        }
    }

    utils::set_echo(true);

    Ok(())
}

fn prompt_line(agent: &Agent) -> String {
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
    if agent.provider.zdr() {
        icons.push("\x1b[36m\x1b[0m");
    }
    let status = icons.join(" ");

    let model = agent.provider.models()
        .into_iter()
        .find(|(_, f)| f == &agent.model)
        .map(|(s, _)| s)
        .unwrap_or(agent.model.clone());

    let cache_creation = if agent.usage.cache_creation_input_tokens > 0 {
        format!("/\x1b[2m↟\x1b[0m{}", render::tokens(agent.usage.cache_creation_input_tokens))
    } else {
        String::new()
    };

    let cache_read = if agent.usage.cache_read_input_tokens > 0 {
        format!("/\x1b[2m⟳\x1b[0m{}", render::tokens(agent.usage.cache_read_input_tokens))
    } else {
        String::new()
    };

    format!(
        "{}{}{} \x1b[1m{}\x1b[0m \x1b[2m({})\x1b[0m · \x1b[2m↑\x1b[0m{}{}{} \x1b[2m↓\x1b[0m{}",
        if status.is_empty() { String::new() } else { format!("{status} · ") },
        agent.save.as_ref().map_or(String::new(), |n| format!("{n} · ")),
        agent.provider.symbol(),
        model,
        agent.thinking,
        render::tokens(agent.usage.input_tokens),
        cache_creation,
        cache_read,
        render::tokens(agent.usage.output_tokens),
    )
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
