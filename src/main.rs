use quasi::{Agent, Renderer, agent, prompt, render, utils};

use std::{env, thread};
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;
use rustyline::error::ReadlineError;

const TICK: Duration = Duration::from_millis(30);

fn main() -> Result<()> {
    let renderer = Renderer::new();
    let renderer2 = renderer.clone();

    ctrlc::set_handler(move || agent::INTERRUPTED.store(true, Ordering::SeqCst))?;

    if utils::check("glow") {
        render::HAS_GLOW.store(true, Ordering::SeqCst);
    }
    if utils::check("bat") {
        render::HAS_BAT.store(true, Ordering::SeqCst);
    }

    thread::spawn(move || {
        loop {
            renderer2.tick();
            thread::sleep(TICK);
        }
    });

    let mut agent = if let Some(name) = env::args().nth(1) {
        Agent::load(renderer.clone(), &name)?
    } else {
        Agent::new(renderer.clone())?
    };

    let mut rl = prompt::editor()?;
    utils::set_echo(false);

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
        let status = icons.join(" ");

        let readline = rl.readline(&format!(
            "{}{}\x1b[38;5;173m\x1b[0m \x1b[1m{}\x1b[0m ({}) · \x1b[31m↑\x1b[0m{} (\x1b[31m↟\x1b[0m{}) \x1b[34m↓\x1b[0m{}\n\x1b[35m⟩\x1b[0m ",
            if status.is_empty() { "".to_string() } else { format!("{status} · ") },
            agent.save.as_ref().map_or("".to_string(), |n| format!("{n} · ")),
            agent.model,
            agent.thinking,
            render::tokens(agent.usage.input_tokens),
            render::tokens(agent.usage.cache_creation_input_tokens),
            render::tokens(agent.usage.output_tokens),
        ));

        match readline {
            Ok(prompt) => {
                if prompt.trim().is_empty() {
                    continue;
                }
                let res = prompt::prompt(&prompt, &mut agent, renderer.clone());

                if let Err(e) = res {
                    renderer.set_status(None);
                    renderer.write_cross(&format!("{e:#}"));
                }
            }
            Err(ReadlineError::Eof) => break,
            _ => continue,
        }
    }

    Ok(())
}
