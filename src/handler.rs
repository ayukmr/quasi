use crate::{agent, utils};
use crate::agent::Agent;
use crate::provider::Prov;

use std::sync::LazyLock;
use std::{env, fs};
use std::sync::atomic::Ordering;
use std::path::{Path, PathBuf};

use anyhow::{Context, Error, Result, anyhow, bail};
use regex::Regex;

pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

fn process_err(process: &str) -> impl Fn(Error) -> Error {
    move |e| { anyhow!("{process} failed: {e}") }
}

pub fn handle(prompt: &str, agent: &mut Agent) -> Result<()> {
    let split: Vec<&str> = prompt.split(' ').collect();

    let cmd = split[0];
    let rest = split.get(1).filter(|s| !s.trim().is_empty());

    let push = |agent: &mut Agent| {
        agent.renderer.push_prompt(prompt, true);
    };
    let push_margin = |agent: &mut Agent| {
        agent.renderer.write_line("");
        agent.renderer.push_prompt(prompt, false);
    };
    let no_arg = || -> Result<()> {
        if rest.is_some() {
            bail!("{cmd} takes no arguments");
        }
        Ok(())
    };
    let req_arg = || -> Result<&&str> {
        rest.context(format!("{cmd} requires an argument"))
    };

    match cmd {
        "/model" => {
            push_margin(agent);
            let model = req_arg()?;

            let full = agent.provider
                .models()
                .into_iter()
                .find(|(s, _)| s == model)
                .context(format!("invalid model id \"{model}\""))?
                .1;

            agent.model = full.to_string();
            agent.renderer.write_check(&format!("model set to {full}"));
        }
        "/think" => {
            push_margin(agent);
            let effort = req_arg()?;

            if EFFORTS.contains(effort) {
                agent.thinking = effort.to_string();
                agent.renderer.write_check(&format!("thinking set to {effort}"));
            } else {
                bail!("invalid thinking effort \"{effort}\"");
            }
        }
        "/provider" => {
            push_margin(agent);
            let prov = req_arg()?;

            let p = Prov::from_str(prov, agent.renderer.clone()).map_err(process_err("swapping"))?;
            agent.swap_provider(p);
            agent.renderer.write_check(&format!("provider swapped to {prov}"));
        }
        "/save" if let Some(name) = rest => {
            push_margin(agent);

            agent.update_save(name).map_err(process_err("saving"))?;
            agent.renderer.write_check(&format!("saved to {name}"));
        }
        "/save" => {
            push_margin(agent);

            let save = agent.save(None).map_err(process_err("saving"))?;
            agent.renderer.write_check(&format!("saved to {save}"));
        }
        "/incognito" => {
            push_margin(agent);
            no_arg()?;

            agent.incognito = !agent.incognito;
            if agent.incognito {
                agent.renderer.write_check("incognito enabled");
            } else {
                agent.renderer.write_check("incognito disabled");
            }
        }
        "/yolo" => {
            push_margin(agent);
            no_arg()?;

            agent.yolo = !agent.yolo;
            if agent.yolo {
                agent.renderer.write_check("yolo enabled");
            } else {
                agent.renderer.write_check("yolo disabled");
            }
        }
        "/fast" => {
            push_margin(agent);
            no_arg()?;

            if agent.provider.set_fast(!agent.provider.fast()).map_err(process_err("setting"))? {
                agent.renderer.write_check("fast mode enabled");
            } else {
                agent.renderer.write_check("fast mode disabled");
            }
        }
        "/zdr" => {
            push_margin(agent);
            no_arg()?;

            if agent.provider.set_zdr(!agent.provider.zdr()).map_err(process_err("setting"))? {
                agent.renderer.write_check("zdr enabled");
            } else {
                agent.renderer.write_check("zdr disabled");
            }
        }
        "/default" => {
            push_margin(agent);
            no_arg()?;

            agent.config.defaults.insert(
                agent.provider.name().to_string(),
                agent.model.clone(),
            );

            agent.config.save().map_err(process_err("setting"))?;
            agent.renderer.write_check(&format!("set default to {}", agent.model));
        }
        "/reload" => {
            push_margin(agent);
            no_arg()?;

            agent.reload().map_err(process_err("reloading"))?;
            agent.renderer.write_check("reloaded tools");
        }
        "/erase" => {
            push_margin(agent);
            no_arg()?;

            agent.erase().map_err(process_err("erasing"))?;
            agent.renderer.write_check("erased save");
        }
        "/rollback" => {
            no_arg()?;

            agent.rollback()
                .map_err(process_err("rolling back"))
                .inspect_err(|_| push_margin(agent))?;
        }
        "/recache" => {
            push_margin(agent);
            no_arg()?;

            agent.provider.recache().map_err(process_err("refreshing"))?;
            agent.renderer.write_check("refreshed cache");
        }
        "/reauth" => {
            push_margin(agent);
            no_arg()?;

            let p = agent.provider.setup(agent.renderer.clone()).map_err(process_err("reauthing"))?;
            agent.provider = p;
            agent.renderer.write_check(&format!("reauthed {}", agent.provider.name()));
        }
        _ => {
            push(agent);
            agent.prompt(prompt)?;

            if !agent.incognito && (agent.save.is_some() || !agent::INTERRUPTED.load(Ordering::SeqCst)) {
                agent.save(None)?;
            }
        }
    }

    Ok(())
}

static BREAK_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w\-_.@~/]").unwrap());

pub fn complete(line: &str, pos: usize, cmds: &[(&str, Option<Vec<&str>>)]) -> Option<(usize, Vec<String>)> {
    let up_to = &line[..pos];
    let start = BREAK_REGEX.find_iter(up_to).last().map_or(0, |m| m.end());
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

        let mut dir = utils::expand_tilde(&base.to_string_lossy());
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

static COMMENT_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^#.*").unwrap());
static PATH_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[^\w@/])(@[\w\-_.@~/]+)").unwrap());
static COMMANDS_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^({})", Prov::CMDS.join("|"))).unwrap());

pub fn highlight(full: &str) -> String {
    let mut hl = full.to_string();
    hl = COMMENT_REGEX.replace_all(&hl, "\x1b[2;3m$0\x1b[22m").to_string();
    hl = PATH_REGEX.replace_all(&hl, "$1\x1b[36m$2\x1b[39m").to_string();
    hl = COMMANDS_REGEX.replace_all(&hl, "\x1b[33m$0\x1b[39m").to_string();
    hl
}
