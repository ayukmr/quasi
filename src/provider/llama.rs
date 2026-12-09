use crate::{prompt, provider::Provider};
use crate::render::Renderer;

use anyhow::{Result, bail, ensure};
use minreq::Request;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize, Serialize)]
pub struct Llama {
    api: String,
    key: Option<String>,
}

#[derive(Deserialize)]
struct Resp {
    data: Vec<Model>,
}
#[derive(Deserialize)]
struct Model {
    id: String,
}
impl Model {
    fn pair(self) -> (String, String) {
        let short = self.id
            .rsplit_once('/')
            .map(|(_, s)| s)
            .unwrap_or(&self.id)
            .to_lowercase();

        (short, self.id)
    }
}

impl Provider for Llama {
    const NAME: &str = "llama";
    const SYMBOL: &str = "\x1b[38;5;202m\x1b[0m";
    const SYSTEM: Option<&str> = None;

    fn api(&self) -> String {
        format!("{}/v1/messages", self.api)
    }
    fn models(&self) -> Vec<(String, String)> {
        minreq::get(format!("{}/models", self.api))
            .send()
            .ok()
            .and_then(|r| r.as_str().map(str::to_string).ok())
            .and_then(|j| serde_json::from_str::<Resp>(&j).ok())
            .map(|r| r.data.into_iter().map(Model::pair).collect())
            .unwrap_or_default()
    }
    fn default(&self) -> String {
        self.models()[0].1.clone()
    }
    fn mini(&self) -> String {
        self.models()[0].1.clone()
    }
    fn provider_options(&self, _fast: bool) -> Option<Value> {
        None
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes_api = (
            "api url⟩ ",
            "       ┃ ",
        );

        let api = loop {
            renderer.flush();

            match prompt::prompt(None, prefixes_api, &[], false) {
                Ok(s) => {
                    let api = s.trim().trim_end_matches('/').to_string();

                    let check = minreq::get(format!("{api}/health"))
                        .send()
                        .map_err(anyhow::Error::from)
                        .and_then(|r| {
                            ensure!(r.status_code == 200, "non-200 status code");
                            Ok(())
                        });

                    if let Err(e) = check {
                        renderer.write_cross(&format!("checking api failed: {e}"));
                    } else {
                        break api;
                    }
                }
                Err(e) => bail!("{e}"),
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

                let check = minreq::get(format!("{api}/props"))
                    .with_header("Authorization", format!("Bearer {key}"))
                    .send()
                    .map_err(anyhow::Error::from)
                    .and_then(|r| {
                        ensure!(r.status_code == 200, "non-200 status code");
                        Ok(())
                    });

                if let Err(e) = check {
                    renderer.write_cross(&format!("checking key failed: {e}"));
                } else {
                    break Some(key);
                }
            } else {
                break None;
            }
        };

        let config = Self { api, key };
        let _ = config.save();
        Ok(config)
    }

    fn ensure(&mut self, _renderer: Renderer) -> Result<()> {
        Ok(())
    }

    fn add_headers(&mut self, req: Request) -> Request {
        if let Some(ref key) = self.key {
            req.with_header("Authorization", format!("Bearer {}", key))
        } else {
            req
        }.with_header("Content-Type", "application/json")
    }
}
