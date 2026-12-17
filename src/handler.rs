use crate::utils;
use crate::agent::{self, Agent};
use crate::provider::Prov;

use std::{env, fs};
use std::sync::atomic::Ordering;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use regex::Regex;

pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

pub fn handle(prompt: &str, agent: &mut Agent) -> Result<()> {
    let split: Vec<&str> = prompt.split(' ').collect();

    let cmd = split[0];
    let rest = split.get(1).filter(|s| !s.trim().is_empty());

    let no_arg = |cmd| -> Result<()> {
        if rest.is_some() {
            bail!("{cmd} takes no arguments");
        }
        Ok(())
    };
    let req_arg = |cmd| -> Result<&&str> {
        rest.context(format!("{cmd} requires an argument"))
    };

    match cmd {
        "/model" => {
            let model = req_arg("/model")?;

            if let Some((_, full)) = agent.provider.models().into_iter().find(|(s, _)| s == model) {
                agent.model = full.to_string();
                agent.renderer.write_check(&format!("model set to {full}"));
            } else {
                agent.renderer.write_cross(&format!("invalid model id \"{model}\""));
            }
        }
        "/think" => {
            let effort = req_arg("/provider")?;

            if EFFORTS.contains(&effort) {
                agent.thinking = effort.to_string();
                agent.renderer.write_check(&format!("thinking set to {effort}"));
            } else {
                agent.renderer.write_cross(&format!("invalid thinking effort \"{effort}\""));
            }
        }
        "/provider" => {
            let prov = req_arg("/provider")?;

            match Prov::from_str(prov, agent.renderer.clone()) {
                Ok(p) => {
                    agent.swap_provider(p);
                    agent.renderer.write_check(&format!("provider swapped to {prov}"));
                }
                Err(e) => agent.renderer.write_cross(&format!("swapping failed: {e}")),
            }
        }
        "/save" if let Some(name) = rest => {
            match agent.update_save(name) {
                Ok(_) => agent.renderer.write_check(&format!("saved to {name}")),
                Err(e) => agent.renderer.write_check(&format!("saving failed: {e}")),
            }
        }
        "/save" => {
            match agent.save() {
                Ok(n) => agent.renderer.write_check(&format!("saved to {n}")),
                Err(e) => agent.renderer.write_check(&format!("saving failed: {e}")),
            }
        }
        "/incognito" => {
            no_arg("/incognito")?;

            agent.incognito = !agent.incognito;
            if agent.incognito {
                agent.renderer.write_check("incognito enabled");
            } else {
                agent.renderer.write_check("incognito disabled");
            }
        }
        "/yolo" => {
            no_arg("/yolo")?;

            agent.yolo = !agent.yolo;
            if agent.yolo {
                agent.renderer.write_check("yolo enabled");
            } else {
                agent.renderer.write_check("yolo disabled");
            }
        }
        "/fast" => {
            no_arg("/fast")?;

            match agent.provider.set_fast(!agent.provider.fast()) {
                Ok(true) => agent.renderer.write_check("fast mode enabled"),
                Ok(false) => agent.renderer.write_check("fast mode disabled"),
                Err(e) => agent.renderer.write_cross(&format!("setting failed: {e}")),
            }
        }
        "/zdr" => {
            no_arg("/zdr")?;

            match agent.provider.set_zdr(!agent.provider.zdr()) {
                Ok(true) => agent.renderer.write_check("zdr enabled"),
                Ok(false) => agent.renderer.write_check("zdr disabled"),
                Err(e) => agent.renderer.write_cross(&format!("setting failed: {e}")),
            }
        }
        "/default" => {
            no_arg("/default")?;

            agent.config.defaults.insert(
                agent.provider.name().to_string(),
                agent.model.clone(),
            );

            match agent.config.save() {
                Ok(_) => agent.renderer.write_check(&format!("set default to {}", agent.model)),
                Err(e) => agent.renderer.write_cross(&format!("setting default failed: {e}")),
            }
        }
        "/reload" => {
            no_arg("/reload")?;

            match agent.reload() {
                Ok(_) => agent.renderer.write_check("reloaded tools"),
                Err(e) => agent.renderer.write_cross(&format!("reloading failed: {e}")),
            }
        }
        "/erase" => {
            no_arg("/erase")?;

            match agent.erase() {
                Ok(_) => agent.renderer.write_check("erased save"),
                Err(e) => agent.renderer.write_cross(&format!("erasing failed: {e}")),
            }
        }
        "/recache" => {
            match agent.provider.recache() {
                Ok(_) => agent.renderer.write_check("refreshed cache"),
                Err(e) => agent.renderer.write_cross(&format!("refreshing failed: {e}")),
            }
        }
        "/reauth" => {
            no_arg("/reauth")?;

            match agent.provider.setup(agent.renderer.clone()) {
                Ok(p) => {
                    agent.provider = p;
                    agent.renderer.write_check(&format!("reauthed {}", agent.provider.name()));
                }
                Err(e) => agent.renderer.write_cross(&format!("reauthing failed: {e}")),
            }
        }
        _ => {
            agent.prompt(prompt)?;
            if !agent.incognito && (agent.save.is_some() || !agent::INTERRUPTED.load(Ordering::SeqCst)) {
                agent.save()?;
            }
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
        files.sort_unstable_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));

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
    hl = Regex::new(r"(?s)^#.*").unwrap().replace_all(&hl, "\x1b[2;3m$0\x1b[22m").to_string();
    hl = Regex::new(r"(^|[^\w@/])(@[\w\-_.@~/]+)").unwrap().replace_all(&hl, "$1\x1b[36m$2\x1b[39m").to_string();
    hl = Regex::new(&format!(r"^({cmds_or})")).unwrap().replace_all(&hl, "\x1b[33m$0\x1b[39m").to_string();
    hl
}
