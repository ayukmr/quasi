use crate::utils;
use crate::{prompt, provider::Provider};
use crate::render::Renderer;

use std::fs;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

#[derive(Debug, Deserialize, Serialize)]
pub struct Vercel {
    key: String,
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
    #[serde(rename = "type")]
    kind: String,
    zdr: String,
    #[serde(deserialize_with = "from_secs")]
    released: SystemTime,
    #[serde(default)]
    tags: Vec<String>,
}
impl Model {
    fn keep(&self) -> bool {
        let suffix = self.id.rsplit_once('-').map_or_default(|(_, l)| l);
        let base = !["fast", "highspeed", "ultrafast", "batch"].contains(&suffix);

        let new = SystemTime::now()
            .duration_since(self.released)
            .is_ok_and(|a| a <= Duration::from_hours(120 * 24));

        self.kind == "language" &&
            (self.zdr == "all" || self.zdr == "some") &&
            self.tags.contains(&"tool-use".to_string()) &&
            base &&
            new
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
fn from_secs<'de, D>(d: D) -> Result<SystemTime, D::Error> where D: Deserializer<'de> {
    u64::deserialize(d).map(|n| UNIX_EPOCH + Duration::from_secs(n))
}

impl Provider for Vercel {
    const NAME: &str = "vercel";
    const SYMBOL: &str = "\x1b[38;5;252m\x1b[0m";
    const SYSTEM: Option<&str> = None;

    fn api(&self) -> String {
        "https://ai-gateway.vercel.sh/v1/messages".to_string()
    }
    fn models(&self) -> Vec<(String, String)> {
        self.models
            .get_or_init(|| Self::read_models())
            .clone()
    }
    fn default(&self) -> String {
        "alibaba/qwen4-max".to_string()
    }
    fn mini(&self) -> String {
        "deepseek/deepseek-v4-flash-0731".to_string()
    }
    fn provider_options(&self, fast: bool) -> Option<Value> {
        let mut gateway = json!({
            "zeroDataRetention": true,
            "caching": "auto",
            "only": [ // providers with proper tool calling
                "anthropic",
                "openai",
                "google",
                "azure",
                "bedrock",
                "alibaba",
                "moonshotai",
                "deepinfra",
                "digitalocean",
                "fireworks",
                "inference-net",
                "modal",
                "morph",
                "nebius",
                "pareto",
                "particle",
                "relace",
                "sail-research",
                "togetherai",
                "wafer",
            ],
        });
        if fast {
            gateway["sort"] = json!("tps");
        }

        Some(json!({ "gateway": gateway }))
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes = (
            "vercel token⟩ ",
            "            ┃ ",
        );

        loop {
            renderer.flush();
            match prompt::prompt(None, None, prefixes, &[], false) {
                Ok(s) => {
                    let key = s.trim();

                    let check = utils::http().get("https://ai-gateway.vercel.sh/v1/credits")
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
                            models: OnceLock::new(),
                        };
                        let _ = config.save();
                        return Ok(config);
                    }
                }
                Err(e) => bail!("{e}"),
            }
        }
    }

    fn ensure(&mut self, _renderer: Renderer) -> Result<()> {
        Ok(())
    }

    fn add_headers(&mut self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> {
        req
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
    }
}

impl Vercel {
    fn read_models() -> Vec<(String, String)> {
        let dir = utils::cache_dir();
        let file = dir.join("vercel-cache.json");

        let json = fs::read_to_string(&file)
            .or_else(|_| {
                let json = utils::http().get("https://ai-gateway.vercel.sh/v1/models")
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
