use crate::utils;
use crate::provider::Provider;
use crate::render::Renderer;

use std::sync::OnceLock;

use anyhow::{Error, Result, ensure};
use serde::{Deserialize, Serialize};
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

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes_api = (
            "\x1b[33mapi url⟩\x1b[0m ",
            "       \x1b[33m┃\x1b[0m ",
        );

        let api = loop {
            let input = renderer.prompt(None, None, prefixes_api, &[], false, false).into_res()?;
            let api = input.trim().trim_end_matches('/').to_string();

            let check = utils::http().get(format!("{api}/health"))
                .call()
                .map_err(Error::from)
                .and_then(|r| {
                    ensure!(r.status() == 200, "non-200 status code");
                    Ok(())
                });

            if let Err(e) = check {
                renderer.write_cross(&format!("checking api failed: {e}"));
            } else {
                break api;
            }
        };

        let prefixes_key = (
            "\x1b[33mkey (optional)⟩\x1b[0m ",
            "              \x1b[33m┃\x1b[0m ",
        );

        let key = loop {
            if let Ok(s) = renderer.prompt(None, None, prefixes_key, &[], true, false).into_res() {
                let key = s.trim().to_string();

                let check = utils::http().get(format!("{api}/props"))
                    .header("Authorization", format!("Bearer {key}"))
                    .call()
                    .map_err(Error::from)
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

    fn add_headers(&self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> {
        if let Some(ref key) = self.key {
            req.header("Authorization", format!("Bearer {}", key))
        } else {
            req
        }.header("Content-Type", "application/json")
    }
}
