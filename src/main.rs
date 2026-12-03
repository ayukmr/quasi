use quasi::{Agent, Renderer, agent, prompt, render, utils};
use quasi::prompt::{CMDS, THINKS};
use quasi::provider::Provider;
use quasi::provider::vercel::Vercel;
use quasi::provider::anthropic::Anthropic;

use std::io::Write;
use std::{env, io, thread};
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

    let provider = env::var("QUASI_PROVIDER").unwrap_or_default();

    match provider.as_str() {
        "anthropic" => repl::<Anthropic>(renderer),
        "vercel" => repl::<Vercel>(renderer),
        _ => repl::<Anthropic>(renderer),
    }
}

fn repl<P: Provider>(renderer: Renderer) -> Result<()> {
    let mut agent: Agent<P> =
        if let Some(name) = env::args().nth(1) {
            Agent::load(renderer.clone(), &name)
        } else {
            Agent::new(renderer.clone())
        }?;

    let _ = CMDS.set(&[
        ("/save", None),
        ("/model", Some(P::MODELS)),
        ("/think", Some(THINKS)),
        ("/incognito", None),
        ("/yolo", None),
        ("/reload", None),
    ]);

    let mut rl = prompt::editor()?;
    let _ = utils::set_echo(false);

    loop {
        renderer.reset();

        let _ = utils::flush_input();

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

        let line = &format!(
            "{}{}{} \x1b[1m{}\x1b[0m \x1b[2m({})\x1b[0m · \x1b[2m↑\x1b[0m{}/\x1b[2m↟\x1b[0m{}/\x1b[2m⟳\x1b[0m{} \x1b[2m↓\x1b[0m{}\n\x1b[35m⟩\x1b[0m ",
            if status.is_empty() { String::new() } else { format!("{status} · ") },
            agent.save.as_ref().map_or(String::new(), |n| format!("{n} · ")),
            P::SYMBOL,
            agent.model.rsplit_once('/').map_or(agent.model.as_str(), |(_, m)| m),
            agent.thinking,
            render::tokens(agent.usage.input_tokens + agent.usage.cache_creation_input_tokens + agent.usage.cache_read_input_tokens),
            render::tokens(agent.usage.cache_creation_input_tokens),
            render::tokens(agent.usage.cache_read_input_tokens),
            render::tokens(agent.usage.output_tokens),
        );
        let readline = rl.readline(line);

        match readline {
            Ok(prompt) => {
                if prompt.trim().is_empty() {
                    continue;
                }

                let up = render::rows(&format!("{line}{prompt} "));
                print!("\x1b[{up}A\r\x1b[J");
                print!("{}\n", render::indent(&prompt));
                io::stdout().flush().ok();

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
