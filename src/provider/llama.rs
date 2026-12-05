use crate::provider::Provider;
use crate::render::Renderer;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize, Serialize)]
pub struct Llama;

impl Provider for Llama {
    const NAME: &str = "llama";
    const API: &str = "http://localhost:9931/v1/messages";
    const SYMBOL: &str = "\x1b[38;5;166m\x1b[0m";
    const SYSTEM: Option<&str> = None;
    const DEFAULT: &str = "ggml-org/LFM3-Omni-2B-GGUF:Q8_0";
    const MINI: &str = "ggml-org/LFM3-Omni-2B-GGUF:Q8_0";
    const MODELS: &[(&str, &str)] = &[
        ("lfm3-omni-2b-gguf", "ggml-org/LFM3-Omni-2B-GGUF:Q8_0")
    ];

    fn get(_renderer: Renderer) -> Result<Self> {
        Ok(Self)
    }

    fn ensure(&mut self, _renderer: Renderer) -> Result<()> {
        Ok(())
    }

    fn add_headers(&mut self, req: minreq::Request) -> minreq::Request {
        req.with_header("Content-Type", "application/json")
    }

    fn provider_options() -> Option<Value> {
        None
    }
}
