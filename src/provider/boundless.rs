use crate::utils;
use crate::provider::Provider;
use crate::render::Renderer;

use std::fs;
use std::sync::OnceLock;

use anyhow::{Error, Result, ensure};
use serde::{Deserialize, Serialize};
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

#[derive(Debug, Deserialize, Serialize)]
pub struct Boundless {
    key: String,
    #[serde(skip, default)]
    models: OnceLock<Vec<(String, String)>>,
}

impl Provider for Boundless {
    const NAME: &str = "boundless";
    const SYMBOL: &str = "\x1b[38;5;104m\x1b[0m";
    const SYSTEM: Option<&str> = None;

    fn api(&self) -> String {
        "https://api.inference.boundless.network/v1/messages".to_string()
    }
    fn models(&self) -> Vec<(String, String)> {
        self.models
            .get_or_init(Self::read_models)
            .clone()
    }
    fn default(&self) -> String {
        "deepseek/deepseek-v4.1-flash-1214".to_string()
    }
    fn mini(&self) -> String {
        "thinkingmachines/inkling-2-mini".to_string()
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes = (
            "\x1b[33mboundless key⟩\x1b[0m ",
            "             \x1b[33m┃\x1b[0m ",
        );

        loop {
            let input = renderer.prompt(None, None, prefixes, &[], false, false).into_res()?;
            let key = input.trim();

            let check = utils::http().get("https://api.inference.boundless.network/v1/credits")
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
                let config = Self {
                    key: key.to_string(),
                    models: OnceLock::new(),
                };
                let _ = config.save();
                return Ok(config);
            }
        }
    }

    fn add_headers(&self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> {
        req
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
    }

    fn recache(&mut self) -> Result<()> {
        fs::remove_file(utils::cache_dir().join("boundless-cache.json"))?;
        *self.models.get_mut().unwrap() = Self::read_models();
        Ok(())
    }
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

impl Boundless {
    fn read_models() -> Vec<(String, String)> {
        let dir = utils::cache_dir();
        let file = dir.join("boundless-cache.json");

        let json = fs::read_to_string(&file)
            .or_else(|_| {
                let json = utils::http().get("https://inference.boundless.network/api/catalog")
                    .call()
                    .and_then(|r| r.into_body().read_to_string())
                    .map_err(Error::from);

                if let Ok(ref j) = json {
                    fs::create_dir_all(&dir)?;
                    let _ = fs::write(file, j);
                }
                json
            })
            .ok();

        let resp = json.and_then(|j| serde_json::from_str::<Resp>(&j).ok());

        resp
            .map(|r| {
                r.data
                    .into_iter()
                    .map(Model::pair)
                    .collect()
            })
            .unwrap_or_default()
    }
}
