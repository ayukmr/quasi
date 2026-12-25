use crate::{handler, utils};
use crate::provider::anthropic::Anthropic;
use crate::provider::vercel::Vercel;
use crate::provider::openrouter::OpenRouter;
use crate::provider::boundless::Boundless;
use crate::provider::llama::Llama;
use crate::render::Renderer;

use std::{env, fs, process};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

pub enum Prov {
    Anthropic(Anthropic),
    Vercel(Vercel),
    OpenRouter(OpenRouter),
    Boundless(Boundless),
    Llama(Llama),
}

macro_rules! delegate {
    ($self:ident, $f:ident $(, $arg:ident)*) => {
        match $self {
            Prov::Anthropic(p) => p.$f($($arg),*),
            Prov::Vercel(p) => p.$f($($arg),*),
            Prov::OpenRouter(p) => p.$f($($arg),*),
            Prov::Boundless(p) => p.$f($($arg),*),
            Prov::Llama(p) => p.$f($($arg),*),
        }
    };
}

macro_rules! delegate_const {
    ($self:ident, $c:ident) => {
        match $self {
            Prov::Anthropic(_) => Anthropic::$c,
            Prov::Vercel(_) => Vercel::$c,
            Prov::OpenRouter(_) => OpenRouter::$c,
            Prov::Boundless(_) => Boundless::$c,
            Prov::Llama(_) => Llama::$c,
        }
    };
}

macro_rules! delegate_static_wrap {
    ($self:ident, $f:ident $(, $arg:ident)*) => {
        match $self {
            Prov::Anthropic(_) => Anthropic::$f($($arg),*).map(|p| Prov::Anthropic(p)),
            Prov::Vercel(_) => Vercel::$f($($arg),*).map(|p| Prov::Vercel(p)),
            Prov::OpenRouter(_) => OpenRouter::$f($($arg),*).map(|p| Prov::OpenRouter(p)),
            Prov::Boundless(_) => Boundless::$f($($arg),*).map(|p| Prov::Boundless(p)),
            Prov::Llama(_) => Llama::$f($($arg),*).map(|p| Prov::Llama(p)),
        }
    };
}

impl Prov {
    pub fn from_env(renderer: Renderer) -> Result<Self> {
        let prov = Prov::from_str(
            &env::var("QUASI_PROVIDER").unwrap_or("anthropic".to_string()),
            renderer.clone()
        );

        match prov {
            Ok(p) => Ok(p),
            Err(e) => {
                renderer.write_cross(&e.to_string());
                renderer.flush();
                process::exit(2);
            }
        }
    }

    pub fn from_str(s: &str, renderer: Renderer) -> Result<Self> {
        let prov = match s {
            "anthropic" => Prov::Anthropic(Anthropic::get(renderer)?),
            "vercel" => Prov::Vercel(Vercel::get(renderer)?),
            "openrouter" => Prov::OpenRouter(OpenRouter::get(renderer)?),
            "boundless" => Prov::Boundless(Boundless::get(renderer)?),
            "llama" => Prov::Llama(Llama::get(renderer)?),
            _ => bail!("invalid provider \"{s}\""),
        };

        if prov.models().is_empty() {
            bail!("failed to find models for provider \"{s}\"");
        }

        Ok(prov)
    }

    pub fn name(&self) -> &'static str { delegate_const!(self, NAME) }
    pub fn symbol(&self) -> &'static str { delegate_const!(self, SYMBOL) }
    pub fn system(&self) -> Option<&'static str> { delegate_const!(self, SYSTEM) }

    pub fn api(&self) -> String { delegate!(self, api) }

    pub fn models(&self) -> Vec<(String, String)> { delegate!(self, models) }
    pub fn default(&self) -> String { delegate!(self, default) }
    pub fn mini(&self) -> String { delegate!(self, mini) }

    pub fn setup(&mut self, renderer: Renderer) -> Result<Self> { delegate_static_wrap!(self, setup, renderer) }
    pub fn ensure(&mut self, renderer: Renderer) -> Result<()> { delegate!(self, ensure, renderer) }

    pub fn fast(&self) -> bool { delegate!(self, fast) }
    pub fn set_fast(&mut self, on: bool) -> Result<bool> { delegate!(self, set_fast, on) }
    pub fn zdr(&self) -> bool { delegate!(self, zdr) }
    pub fn set_zdr(&mut self, on: bool) -> Result<bool> { delegate!(self, set_zdr, on) }

    pub fn add_headers(&self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> { delegate!(self, add_headers, req) }
    pub fn add_fields(&self, body: &mut Value) { delegate!(self, add_fields, body) }
    pub fn recache(&mut self) -> Result<()> { delegate!(self, recache) }

    pub const CMDS: &[&str] = &[
        "/model",
        "/think",
        "/provider",
        "/save",
        "/incognito",
        "/yolo",
        "/fast",
        "/zdr",
        "/default",
        "/reload",
        "/erase",
        "/rollback",
        "/recache",
        "/reauth",
    ];

    pub fn cmds(&self) -> Vec<(&str, Option<Vec<String>>)> {
        vec![
            ("/model", Some(self.models().into_iter().map(|(s, _)| s).collect())),
            ("/think", Some(handler::EFFORTS.iter().map(|t| t.to_string()).collect())),
            ("/provider", Some(vec!["anthropic".to_string(), "vercel".to_string(), "openrouter".to_string(), "boundless".to_string(), "llama".to_string()])),
            ("/save", None),
            ("/incognito", None),
            ("/yolo", None),
            ("/fast", None),
            ("/zdr", None),
            ("/default", None),
            ("/reload", None),
            ("/erase", None),
            ("/rollback", None),
            ("/recache", None),
            ("/reauth", None),
        ]
    }
}

pub trait Provider {
    const NAME: &str;
    const SYMBOL: &str;
    const SYSTEM: Option<&str>;

    fn api(&self) -> String;
    fn models(&self) -> Vec<(String, String)>;
    fn default(&self) -> String;
    fn mini(&self) -> String;

    fn setup(renderer: Renderer) -> Result<Self> where Self: Sized;
    fn ensure(&mut self, _renderer: Renderer) -> Result<()> { Ok(()) }

    fn fast(&self) -> bool { false }
    fn set_fast(&mut self, _on: bool) -> Result<bool> { bail!("provider does not support fast mode"); }
    fn zdr(&self) -> bool { false }
    fn set_zdr(&mut self, _on: bool) -> Result<bool> { bail!("provider does not support zdr"); }

    fn add_headers(&self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> { req }
    fn add_fields(&self, _body: &mut Value) {}

    fn recache(&mut self) -> Result<()> { bail!("no provider cache files"); }

    fn get(renderer: Renderer) -> Result<Self> where Self: Sized + for<'a> Deserialize<'a> {
        Self::load().or_else(|_| Self::setup(renderer))
    }

    fn load() -> Result<Self> where Self: Sized + for<'a> Deserialize<'a> {
        let file = utils::provider_dir().join(format!("{}.json", Self::NAME));
        let json = fs::read_to_string(file)?;
        let config = serde_json::from_str(&json)?;

        Ok(config)
    }

    fn save(&self) -> Result<()> where Self: Serialize {
        let json = serde_json::to_string_pretty(self)?;

        let dir = utils::provider_dir();
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(format!("{}.json", Self::NAME)), json)?;

        Ok(())
    }
}
