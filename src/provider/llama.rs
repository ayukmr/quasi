use crate::{prompt, provider::Provider};
use crate::render::Renderer;

use std::process;

use anyhow::{Result, ensure};
use minreq::Request;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize, Serialize)]
pub struct Llama {
    api: String,
    key: Option<String>,
}

impl Provider for Llama {
    const NAME: &str = "llama";
    const SYMBOL: &str = "\x1b[38;5;202m\x1b[0m";
    const SYSTEM: Option<&str> = None;
    const DEFAULT: &str = "ggml-org/Inkling-2-Mini-GGUF:IQ4_NL";
    const MINI: &str = "ggml-org/Inkling-2-Mini-GGUF:IQ4_NL";
    const MODELS: &[(&str, &str)] = &[
        ("inkling-2-mini", "ggml-org/Inkling-2-Mini-GGUF:IQ4_NL")
    ];

    fn get(renderer: Renderer) -> Result<Self> {
        Self::load().or_else(|_| Ok(Self::prompt(renderer)))
    }

    fn ensure(&mut self, _renderer: Renderer) -> Result<()> {
        Ok(())
    }

    fn add_headers(&mut self, req: Request) -> Request {
        if let Some(ref ky) = self.key {
            req.with_header("Authorization", format!("Bearer {}", ky))
        } else {
            req
        }.with_header("Content-Type", "application/json")
    }

    fn api(&self) -> String {
        self.api.clone()
    }

    fn provider_options() -> Option<Value> {
        None
    }
}

impl Llama {
    fn prompt(renderer: Renderer) -> Self {
        let prefixes_api = (
            "api url⟩ ",
            "       ┃ ",
        );

        let api = loop {
            renderer.flush();

            if let Ok(s) = prompt::prompt(None, prefixes_api, &[], false) {
                let api = s.trim().trim_end_matches('/').to_string();

                let resp = minreq::get(format!("{api}/health")).send();
                let check = resp
                    .map_err(anyhow::Error::from)
                    .and_then(|r| {
                        ensure!(r.status_code == 200, "non-200 status code");
                        Ok(())
                    });

                if let Err(e) = check {
                    renderer.write_cross(&format!("{e:#}"));
                } else {
                    break api;
                }
            } else {
                process::exit(2);
            }
        };

        let prefixes_key = (
            "key (optional)⟩ ",
            "              ┃ ",
        );

        let key = loop {
            renderer.flush();

            if let Ok(s) = prompt::prompt(None, prefixes_key, &[], true) {
                let key = s.trim().to_string();

                let resp = minreq::get(format!("{api}/props"))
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
                    break Some(key);
                }
            } else {
                break None;
            }
        };

        let config = Self { api, key };
        let _ = config.save();
        config
    }
}
