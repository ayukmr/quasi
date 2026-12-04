use std::fs;

use crate::{Renderer, utils};

use anyhow::Result;
use minreq::Request;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub trait Provider {
    const NAME: &str;
    const API: &str;
    const SYMBOL: &str;
    const SYSTEM: &str;
    const DEFAULT: &str;
    const MINI: &str;
    const MODELS: &[(&str, &str)];
    const MODELS_SHORT: &[&str];

    fn get(renderer: Renderer) -> Result<Self> where Self: Sized;
    fn ensure(&mut self, renderer: Renderer) -> Result<()>;
    fn add_headers(&mut self, req: Request) -> Request;
    fn provider_options() -> Option<Value>;

    fn load() -> Result<Self> where Self: Sized + for<'a> Deserialize<'a> {
        let file = utils::config_dir().join(format!("{}.json", Self::NAME));
        let json = fs::read_to_string(file)?;
        let creds = serde_json::from_str(&json)?;

        Ok(creds)
    }

    fn save(&self) -> Result<()> where Self: Serialize {
        let json = serde_json::to_string_pretty(self)?;

        let dir = utils::config_dir();
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(format!("{}.json", Self::NAME)), json)?;

        Ok(())
    }
}
