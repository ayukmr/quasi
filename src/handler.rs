use crate::utils;
use crate::agent::{self, Agent};
use crate::provider::Prov;

use std::{env, fs};
use std::sync::atomic::Ordering;
use std::path::{Path, PathBuf};

use anyhow::Result;
use regex::Regex;

pub const THINKS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

pub fn handle(prompt: &str, agent: &mut Agent) -> Result<()> {
    if prompt == "/save" {
        agent.save()?;
        if let Some(ref save) = agent.save {
            agent.renderer.write_check(&format!("saved to {save}"));
        }
    } else if let Some(name) = prompt.strip_prefix("/save ") {
        agent.update_save(name)?;
        agent.renderer.write_check(&format!("saved to {name}"));
    } else if let Some(model) = prompt.strip_prefix("/model ") {
        if let Some((_, full)) = agent.provider.models().into_iter().find(|(s, _)| s == model) {
            agent.model = full.to_string();
            agent.renderer.write_check(&format!("model set to {full}"));
        } else {
            agent.renderer.write_cross(&format!("invalid model id \"{model}\""));
        }
    } else if let Some(think) = prompt.strip_prefix("/think ") {
        if THINKS.contains(&think) {
            agent.thinking = think.to_string();
            agent.renderer.write_check(&format!("thinking set to {think}"));
        } else {
            agent.renderer.write_cross(&format!("invalid thinking level \"{think}\""));
        }
    } else if let Some(prov) = prompt.strip_prefix("/provider ") {
        match Prov::from_str(prov, agent.renderer.clone()) {
            Ok(p) => {
                agent.swap_provider(p);
                agent.renderer.write_check(&format!("provider swapped to {prov}"));
            }
            Err(e) => agent.renderer.write_cross(&format!("swapping failed: {e}")),
        }
    } else if prompt == "/incognito" {
        agent.incognito = !agent.incognito;
        if agent.incognito {
            agent.renderer.write_check("incognito enabled");
        } else {
            agent.renderer.write_cross("incognito disabled");
        }
    } else if prompt == "/yolo" {
        agent.yolo = !agent.yolo;
        if agent.yolo {
            agent.renderer.write_check("yolo enabled");
        } else {
            agent.renderer.write_cross("yolo disabled");
        }
    } else if prompt == "/fast" {
        agent.fast = !agent.fast;
        if agent.fast {
            agent.renderer.write_check("fast mode enabled");
        } else {
            agent.renderer.write_cross("fast mode disabled");
        }
    } else if prompt == "/reload" {
        agent.reload()?;
        agent.renderer.write_check("reloaded tools");
    } else if prompt == "/reauth" {
        match agent.provider.setup(agent.renderer.clone()) {
            Ok(p) => {
                agent.provider = p;
                agent.renderer.write_check(&format!("reauthed {}", agent.provider.name()));
            }
            Err(e) => agent.renderer.write_cross(&format!("reauthing failed: {e}")),
        }
    } else if prompt == "/erase" {
        match agent.erase() {
            Ok(_) => agent.renderer.write_check("erased save"),
            Err(e) => agent.renderer.write_cross(&format!("erasing failed: {e}")),
        }
    } else {
        agent.prompt(prompt)?;
        if !agent.incognito && (agent.save.is_some() || !agent::INTERRUPTED.load(Ordering::SeqCst)) {
            agent.save()?;
        }
    }

    Ok(())
}

pub fn complete(line: &str, pos: usize, cmds: &[(&str, Option<Vec<&str>>)]) -> Option<(usize, Vec<String>)> {
    let up_to = &line[..pos];

    let brk = Regex::new(r"[^\w\-_.@~/]").unwrap();
    let start = brk.find_iter(up_to).last().map_or(0, |m| m.end());

    let cur = &line[start..pos];

    if line[start..].starts_with('@') {
        if start + 1 > pos {
            return None;
        }
        let prefix = &line[start + 1..pos];

        let raw = PathBuf::from(prefix);
        let (base, name_prefix) = if prefix.is_empty() || prefix.ends_with("/") {
            (raw, "")
        } else {
            (
                raw.parent().unwrap_or(Path::new(".")).to_path_buf(),
                raw.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            )
        };

        let mut dir = utils::expand_tilde_path(&base);
        if dir.is_relative() {
            let cwd = env::current_dir().ok()?;
            dir = Path::join(cwd.as_path(), dir);
        }

        let Ok(entries) = fs::read_dir(dir) else {
            return None;
        };

        let mut files: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(name_prefix))
            .map(|e| {
                let p = e.path();
                let s = base.join(p.file_name().unwrap()).to_string_lossy().to_string();
                if p.is_dir() { s + "/" } else { s }
            })
            .collect();
        files.sort();

        return Some((start + 1, files));
    }

    let all: Vec<&str> = cmds.iter().map(|(c, _)| *c).collect();
    let prefix = &line[..line.find(' ').unwrap_or(0)];

    let poss = if let Some((_, Some(arg))) = cmds.iter().find(|(c, _)| c == &prefix) {
        arg
    } else if !up_to.contains(' ') && up_to.starts_with('/') {
        all.as_slice()
    } else {
        return None;
    };

    let matches = poss
        .iter()
        .filter(|c| c.starts_with(cur))
        .map(|c| c.to_string())
        .collect();

    Some((start, matches))
}

pub fn highlight(full: &str, cmds: &[(&str, Option<Vec<String>>)]) -> String {
    let cmds_or = cmds
        .iter()
        .map(|(c, _)| regex::escape(c))
        .collect::<Vec<_>>()
        .join("|");

    let mut hl = full.to_string();
    hl = Regex::new(r"^#.*").unwrap().replace_all(&hl, "\x1b[2m$0\x1b[0m").to_string();
    hl = Regex::new(r"(^|[^\w@/])(@[\w\-_.@~/]+)").unwrap().replace_all(&hl, "$1\x1b[36m$2\x1b[0m").to_string();
    hl = Regex::new(&format!(r"^({cmds_or})")).unwrap().replace_all(&hl, "\x1b[33m$0\x1b[0m").to_string();
    hl
}
