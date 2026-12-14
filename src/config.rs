use crate::utils;

use std::fs;
use std::collections::HashMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
pub struct Config {
    pub defaults: HashMap<String, String>,
}

impl Config {
    pub fn get() -> Self {
        Self::load().unwrap_or_default()
    }

    pub fn load() -> Result<Self> {
        let file = utils::config_dir().join("quasi.json");
        let json = fs::read_to_string(file)?;
        let config = serde_json::from_str(&json)?;

        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;

        let dir = utils::config_dir();
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("quasi.json"), json)?;

        Ok(())
    }
}
