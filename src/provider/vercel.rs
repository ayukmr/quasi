use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::utils;
use crate::{prompt, provider::Provider};
use crate::render::Renderer;

use anyhow::{Result, bail, ensure};
use minreq::Request;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Serialize)]
pub struct Vercel {
    key: String,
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
        let dir = utils::cache_dir();
        let file = dir.join("vercel-cache.json");

        fs::read_to_string(&file)
            .or_else(|_| {
                let json = minreq::get("https://ai-gateway.vercel.sh/v1/models")
                    .send()
                    .and_then(|r| r.as_str().map(str::to_string))
                    .map_err(anyhow::Error::from);

                if let Ok(ref j) = json {
                    fs::create_dir_all(&dir)?;
                    let _ = fs::write(file, j);
                }
                json
            })
            .ok()
            .and_then(|j| serde_json::from_str::<Resp>(&j).ok())
            .map(|r| {
                r.data
                    .into_iter()
                    .filter(|m| {
                        let suffix = m.id.rsplit_once('-').map_or("", |(_, l)| l);
                        let base = !["fast", "highspeed", "ultrafast", "batch"].contains(&suffix);

                        let new = SystemTime::now()
                            .duration_since(m.released)
                            .is_ok_and(|a| a <= Duration::from_hours(120 * 24));

                        m.kind == "language" &&
                            (m.zdr == "all" || m.zdr == "some") &&
                            m.tags.contains(&"tool-use".to_string()) &&
                            base &&
                            new
                    })
                    .map(Model::pair)
                    .collect()
            })
            .unwrap_or_default()
    }
    fn default(&self) -> String {
        "deepseek/deepseek-v4.1-flash-1017".to_string()
    }
    fn mini(&self) -> String {
        "deepseek/deepseek-v4-flash-0731".to_string()
    }
    fn provider_options(&self, fast: bool) -> Option<Value> {
        Some(json!({
            "gateway": {
                "zeroDataRetention": true,
                "sort": if fast { "tps" } else { "cost" },
                "caching": "auto",
            },
        }))
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        let prefixes = (
            "vercel token⟩ ",
            "            ┃ ",
        );

        loop {
            renderer.flush();
            match prompt::prompt(None, prefixes, &[], false) {
                Ok(s) => {
                    let key = s.trim();

                    let check = minreq::get("https://ai-gateway.vercel.sh/v1/credits")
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
                        let config = Self { key: key.to_string() };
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

    fn add_headers(&mut self, req: Request) -> Request {
        req
            .with_header("Authorization", format!("Bearer {}", self.key))
            .with_header("Content-Type", "application/json")
    }
}
