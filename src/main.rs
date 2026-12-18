use quasi::run;
use quasi::render::Renderer;

use std::{process, thread};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(30);

fn main() {
    let renderer = Renderer::new();

    let r = renderer.clone();
    thread::spawn(move || {
        loop {
            r.tick();
            thread::sleep(TICK);
        }
    });

    let r = renderer.clone();
    if let Err(e) = run::run(r) {
        renderer.write_cross(&e.to_string());
        renderer.flush();
        process::exit(2);
    }
}
