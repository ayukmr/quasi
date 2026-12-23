use crate::utils;
use crate::provider::Provider;
use crate::render::Renderer;

use std::fs;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Error, Result, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

#[derive(Debug, Deserialize, Serialize)]
pub struct Vercel {
    key: String,
    #[serde(skip, default)]
    fast: bool,
    #[serde(skip, default)]
    zdr: bool,
    #[serde(skip, default)]
    models: OnceLock<Vec<(String, String)>>,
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
            .get_or_init(Self::read_models)
            .clone()
    }
    fn default(&self) -> String {
        "deepseek/deepseek-v4.1-flash-1214".to_string()
    }
    fn mini(&self) -> String {
        "deepseek/deepseek-v4-flash-0731".to_string()
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes = (
            "\x1b[33mvercel key⟩\x1b[0m ",
            "          \x1b[33m┃\x1b[0m ",
        );

        loop {
            let input = renderer.prompt(None, None, prefixes, &[], false, false).into_res()?;
            let key = input.trim();

            let check = utils::http().get("https://ai-gateway.vercel.sh/v1/credits")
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
            .header("Content-Type", "application/json")
    }
    fn add_fields(&self, body: &mut Value) {
        let mut gateway = json!({ "caching": "auto" });
        if self.fast {
            gateway["sort"] = json!("tps");
        }
        if self.zdr {
            gateway["zeroDataRetention"] = json!(true);
        }

        body["providerOptions"] = json!({ "gateway": gateway });
    }

    fn recache(&mut self) -> Result<()> {
        fs::remove_file(utils::cache_dir().join("vercel-cache.json"))?;
        *self.models.get_mut().unwrap() = Self::read_models();
        Ok(())
    }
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
    #[serde(rename = "type")]
    kind: String,
    #[serde(deserialize_with = "from_secs")]
    released: SystemTime,
    #[serde(default)]
    tags: Vec<String>,
}
impl Model {
    fn keep(&self) -> bool {
        let suffix = self.id.rsplit_once('-').map_or("", |(_, l)| l);
        let base = !["fast", "highspeed", "ultrafast", "batch"].contains(&suffix);

        let new = SystemTime::now()
            .duration_since(self.released)
            .is_ok_and(|a| a <= Duration::from_hours(120 * 24));

        self.kind == "language" && self.tags.contains(&"tool-use".to_string()) && base && new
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

impl Vercel {
    fn read_models() -> Vec<(String, String)> {
        let dir = utils::cache_dir();
        let file = dir.join("vercel-cache.json");

        let json = fs::read_to_string(&file)
            .or_else(|_| {
                let json = utils::http().get("https://ai-gateway.vercel.sh/v1/models")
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
                    .filter(Model::keep)
                    .map(Model::pair)
                    .collect()
            })
            .unwrap_or_default()
    }
}
