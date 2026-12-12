use crate::utils;
use crate::{prompt, provider::Provider};
use crate::render::Renderer;

use std::sync::OnceLock;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

#[derive(Debug, Deserialize, Serialize)]
pub struct Llama {
    api: String,
    key: Option<String>,
    #[serde(skip, default)]
    models: OnceLock<Vec<(String, String)>>,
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
        self.models
            .get_or_init(|| {
                utils::http().get(format!("{}/models", self.api))
                    .call()
                    .ok()
                    .and_then(|r| r.into_body().read_to_string().ok())
                    .and_then(|j| serde_json::from_str::<Resp>(&j).ok())
                    .map(|r| r.data.into_iter().map(Model::pair).collect())
                    .unwrap_or_default()
            })
            .clone()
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

            match prompt::prompt(None, None, prefixes_api, &[], false) {
                Ok(s) => {
                    let api = s.trim().trim_end_matches('/').to_string();

                    let check = utils::http().get(format!("{api}/health"))
                        .call()
                        .map_err(anyhow::Error::from)
                        .and_then(|r| {
                            ensure!(r.status() == 200, "non-200 status code");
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

            if let Ok(s) = prompt::prompt(None, None, prefixes_key, &[], true) {
                let key = s.trim().to_string();

                let check = utils::http().get(format!("{api}/props"))
                    .header("Authorization", format!("Bearer {key}"))
                    .call()
                    .map_err(anyhow::Error::from)
                    .and_then(|r| {
                        ensure!(r.status() == 200, "non-200 status code");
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

        let config = Self { api, key, models: OnceLock::new() };
        let _ = config.save();
        Ok(config)
    }

    fn ensure(&mut self, _renderer: Renderer) -> Result<()> {
        Ok(())
    }

    fn add_headers(&mut self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> {
        if let Some(ref key) = self.key {
            req.header("Authorization", format!("Bearer {}", key))
        } else {
            req
        }.header("Content-Type", "application/json")
    }
}
