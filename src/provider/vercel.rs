use crate::{prompt, provider::Provider};
use crate::render::Renderer;

use std::process;

use anyhow::{Result, ensure};
use minreq::Request;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Serialize)]
pub struct Vercel {
    key: String,
}

impl Provider for Vercel {
    const NAME: &str = "vercel";
    const SYMBOL: &str = "\x1b[38;5;252m\x1b[0m";
    const SYSTEM: Option<&str> = None;
    const DEFAULT: &str = "moonshotai/kimi-k3.1-pro";
    const MINI: &str = "deepseek/deepseek-v4-flash-0731";
    const MODELS: &[(&str, &str)] = &[
        ("deepseek-v4.1-flash-1017", "deepseek/deepseek-v4.1-flash-1017"),
        ("kimi-k3.1-pro", "moonshotai/kimi-k3.1-pro"),
        ("ergo-1.0", "amazon/ergo-1.0"),
        ("gemini-4-hydrogen", "google/gemini-4-hydrogen"),
    ];

    fn get(renderer: Renderer) -> Result<Self> {
        Self::load().or_else(|_| Ok(Self::prompt(renderer)))
    }

    fn ensure(&mut self, _renderer: Renderer) -> Result<()> {
        Ok(())
    }

    fn add_headers(&mut self, req: Request) -> Request {
        req
            .with_header("Authorization", format!("Bearer {}", self.key))
            .with_header("Content-Type", "application/json")
    }

    fn api(&self) -> String {
        "https://ai-gateway.vercel.sh/v1/messages".to_string()
    }

    fn provider_options() -> Option<Value> {
        Some(json!({
            "gateway": {
                "zeroDataRetention": true,
                "sort": "cost",
                "caching": "auto",
            },
        }))
    }
}

impl Vercel {
    fn prompt(renderer: Renderer) -> Self {
        let prefixes = (
            "vercel token⟩ ",
            "            ┃ ",
        );

        loop {
            renderer.flush();
            if let Ok(s) = prompt::prompt(None, prefixes, &[], false) {
                let key = s.trim();

                let resp = minreq::get("https://ai-gateway.vercel.sh/v1/credits")
                    .with_header("Authorization", format!("Bearer {key}"))
                    .send();

                let check = resp
                    .map_err(anyhow::Error::from)
                    .and_then(|r| {
                        ensure!(r.status_code == 200, "non-200 status code");
                        Ok(())
                    });

                if let Err(e) = check {
                    renderer.write_cross(&format!("{e:#}"));
                } else {
                    let config = Self { key: key.to_string() };
                    let _ = config.save();
                    return config;
                }
            } else {
                process::exit(2);
            }
        }
    }
}
