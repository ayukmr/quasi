use quasi::{Agent, Renderer, agent, handler, prompt, render, utils};
use quasi::handler::{CMDS, THINKS};
use quasi::provider::Provider;
use quasi::provider::vercel::Vercel;
use quasi::provider::anthropic::Anthropic;

use std::{env, thread};
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;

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

    match env::var("QUASI_PROVIDER").as_deref() {
        Ok("anthropic") => repl::<Anthropic>(renderer),
        Ok("vercel") => repl::<Vercel>(renderer),
        Err(_) => repl::<Anthropic>(renderer),
        Ok(s) => {
            renderer.write_cross(&format!("invalid provider \"{s}\""));
            renderer.flush();
            Ok(())
        },
    }
}

fn repl<P: Provider>(renderer: Renderer) -> Result<()> {
    let mut agent: Agent<P> = if let Some(name) = env::args().nth(1) {
        Agent::load(renderer.clone(), &name)
    } else {
        Agent::new(renderer.clone())
    }?;

    let _ = CMDS.set(vec![
        ("/save", None),
        ("/model", Some(P::MODELS.iter().map(|(n, _)| *n).collect::<Vec<_>>())),
        ("/think", Some(THINKS.to_vec())),
        ("/incognito", None),
        ("/yolo", None),
        ("/reload", None),
    ]);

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

        let line = format!(
            "{}{}{} \x1b[1m{}\x1b[0m \x1b[2m({})\x1b[0m · \x1b[2m↑\x1b[0m{}/\x1b[2m↟\x1b[0m{}/\x1b[2m⟳\x1b[0m{} \x1b[2m↓\x1b[0m{}",
            if status.is_empty() { String::new() } else { format!("{status} · ") },
            agent.save.as_ref().map_or(String::new(), |n| format!("{n} · ")),
            P::SYMBOL,
            P::MODELS.iter().find(|(_, f)| f == &agent.model).unwrap().0,
            agent.thinking,
            render::tokens(agent.usage.input_tokens + agent.usage.cache_creation_input_tokens + agent.usage.cache_read_input_tokens),
            render::tokens(agent.usage.cache_creation_input_tokens),
            render::tokens(agent.usage.cache_read_input_tokens),
            render::tokens(agent.usage.output_tokens),
        );
        let readline = prompt::prompt(Some(&line), ("\x1b[35m┃\x1b[0m ", "\x1b[35m┃\x1b[0m "));

        match readline {
            Ok(prompt) => {
                if prompt.trim().is_empty() {
                    continue;
                }

                let res = handler::handle(&prompt, &mut agent, renderer.clone());

                if let Err(e) = res {
                    renderer.set_status(None);
                    renderer.write_cross(&format!("{e:#}"));
                }
            }
            _ => break,
        }
    }

    println!();

    Ok(())
}
