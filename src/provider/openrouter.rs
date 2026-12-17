use crate::{prompt, utils};
use crate::provider::Provider;
use crate::render::Renderer;

use std::fs;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

#[derive(Debug, Deserialize, Serialize)]
pub struct OpenRouter {
    key: String,
    #[serde(skip, default)]
    fast: bool,
    #[serde(skip, default)]
    zdr: bool,
    #[serde(skip, default)]
    models: OnceLock<Vec<(String, String)>>,
}

#[derive(Deserialize)]
struct Resp {
    data: Vec<Model>,
}
fn from_secs<'de, D>(d: D) -> Result<SystemTime, D::Error> where D: Deserializer<'de> {
    u64::deserialize(d).map(|n| UNIX_EPOCH + Duration::from_secs(n))
}
#[derive(Deserialize)]
struct Model {
    id: String,
    #[serde(deserialize_with = "from_secs")]
    created: SystemTime,
    supported_parameters: Vec<String>,
    architecture: Architecture,
}
#[derive(Deserialize)]
struct Architecture {
    modality: String,
}
impl Model {
    fn keep(&self) -> bool {
        let suffix = self.id.rsplit_once(':').map_or("", |(_, l)| l);
        let base = !["batch", "tee"].contains(&suffix);

        let new = SystemTime::now()
            .duration_since(self.created)
            .is_ok_and(|a| a <= Duration::from_hours(120 * 24));

        self.architecture.modality.ends_with("->text") &&
            self.supported_parameters.contains(&"tools".to_string()) && base && new
    }

    fn pair(self) -> (String, String) {
        let short = self.id
            .rsplit_once('/')
            .map(|(_, s)| s)
            .unwrap_or(&self.id)
            .to_lowercase();

        (short, self.id)
    }
}

impl Provider for OpenRouter {
    const NAME: &str = "openrouter";
    const SYMBOL: &str = "\x1b[38;5;191m󰃻\x1b[0m";
    const SYSTEM: Option<&str> = None;

    fn api(&self) -> String {
        "https://openrouter.ai/api/v1/messages".to_string()
    }
    fn models(&self) -> Vec<(String, String)> {
        self.models
            .get_or_init(Self::read_models)
            .clone()
    }
    fn default(&self) -> String {
        "deepseek/deepseek-v4.1-flash-1017".to_string()
    }
    fn mini(&self) -> String {
        "deepseek/deepseek-v4-flash-0731".to_string()
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes = (
            "openrouter key⟩ ",
            "              ┃ ",
        );

        loop {
            renderer.flush();

            let input = prompt::prompt(None, None, prefixes, &[], false)?;
            let key = input.trim();

            let check = utils::http().get("https://openrouter.ai/api/v1/key")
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
                let config = Self {
                    key: key.to_string(),
                    fast: false,
                    zdr: false,
                    models: OnceLock::new(),
                };
                let _ = config.save();
                return Ok(config);
            }
        }
    }

    fn fast(&self) -> bool {
        self.fast
    }
    fn set_fast(&mut self, on: bool) -> Result<bool> {
        self.fast = on;
        Ok(on)
    }
    fn zdr(&self) -> bool {
        self.zdr
    }
    fn set_zdr(&mut self, on: bool) -> Result<bool> {
        self.zdr = on;
        Ok(on)
    }

    fn add_headers(&self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> {
        req
            .header("Authorization", format!("Bearer {}", self.key))
            .header("X-Anthropic-Beta", "structured-outputs-2025-11-13")
            .header("Content-Type", "application/json")
    }
    fn add_fields(&self, body: &mut Value) {
        let mut provider = json!({});
        if self.fast {
            provider["sort"] = json!("throughput");
        }
        if self.zdr {
            provider["zdr"] = json!(true);
        }

        body["provider"] = provider;
    }

    fn recache(&mut self) -> Result<()> {
        fs::remove_file(utils::cache_dir().join("openrouter-cache.json"))?;
        *self.models.get_mut().unwrap() = Self::read_models();
        Ok(())
    }
}

impl OpenRouter {
    fn read_models() -> Vec<(String, String)> {
        let dir = utils::cache_dir();
        let file = dir.join("openrouter-cache.json");

        let json = fs::read_to_string(&file)
            .or_else(|_| {
                let json = utils::http().get("https://openrouter.ai/api/v1/models")
                    .call()
                    .and_then(|r| r.into_body().read_to_string())
                    .map_err(anyhow::Error::from);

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
                    .filter(Model::keep)
                    .map(Model::pair)
                    .collect()
            })
            .unwrap_or_default()
    }
}
