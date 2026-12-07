use std::fs;

use crate::{handler, utils};
use crate::provider::anthropic::Anthropic;
use crate::provider::vercel::Vercel;
use crate::provider::llama::Llama;
use crate::render::Renderer;

use anyhow::{Result, bail};
use minreq::Request;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub enum Prov {
    Anthropic(Anthropic),
    Vercel(Vercel),
    Llama(Llama),
}

macro_rules! delegate {
    ($self:ident, $f:ident $(, $arg:ident)*) => {
        match $self {
            Prov::Anthropic(p) => p.$f($($arg),*),
            Prov::Vercel(p) => p.$f($($arg),*),
            Prov::Llama(p) => p.$f($($arg),*),
        }
    };
}

macro_rules! delegate_static {
    ($self:ident, $f:ident $(, $arg:ident)*) => {
        match $self {
            Prov::Anthropic(_) => Anthropic::$f($($arg),*),
            Prov::Vercel(_) => Vercel::$f($($arg),*),
            Prov::Llama(_) => Llama::$f($($arg),*),
        }
    };
}

macro_rules! delegate_const {
    ($self:ident, $c:ident) => {
        match $self {
            Prov::Anthropic(_) => Anthropic::$c,
            Prov::Vercel(_) => Vercel::$c,
            Prov::Llama(_) => Llama::$c,
        }
    };
}

macro_rules! delegate_static_wrap {
    ($self:ident, $f:ident $(, $arg:ident)*) => {
        match $self {
            Prov::Anthropic(_) => Anthropic::$f($($arg),*).map(|p| Prov::Anthropic(p)),
            Prov::Vercel(_) => Vercel::$f($($arg),*).map(|p| Prov::Vercel(p)),
            Prov::Llama(_) => Llama::$f($($arg),*).map(|p| Prov::Llama(p)),
        }
    };
}

impl Prov {
    pub fn from_str(s: &str, renderer: Renderer) -> Result<Self> {
        let prov = match s {
            "anthropic" => Prov::Anthropic(Anthropic::get(renderer)?),
            "vercel" => Prov::Vercel(Vercel::get(renderer)?),
            "llama" => Prov::Llama(Llama::get(renderer)?),
            _ => bail!("invalid provider \"{s}\""),
        };

        Ok(prov)
    }

    pub fn name(&self) -> &'static str { delegate_const!(self, NAME) }
    pub fn symbol(&self) -> &'static str { delegate_const!(self, SYMBOL) }
    pub fn system(&self) -> Option<&'static str> { delegate_const!(self, SYSTEM) }
    pub fn default(&self) -> &'static str { delegate_const!(self, DEFAULT) }
    pub fn mini(&self) -> &'static str { delegate_const!(self, MINI) }
    pub fn models(&self) -> &'static [(&'static str, &'static str)] { delegate_const!(self, MODELS) }

    pub fn setup(&mut self, renderer: Renderer) -> Result<Self> {
        delegate_static_wrap!(self, setup, renderer)
    }
    pub fn ensure(&mut self, renderer: Renderer) -> Result<()> {
        delegate!(self, ensure, renderer)
    }
    pub fn add_headers(&mut self, req: Request) -> Request {
        delegate!(self, add_headers, req)
    }
    pub fn api(&self) -> String {
        delegate!(self, api)
    }
    pub fn provider_options(&self) -> Option<Value> {
        delegate_static!(self, provider_options)
    }

    pub fn cmds(&self) -> Vec<(&str, Option<Vec<&str>>)> {
        vec![
            ("/save", None),
            ("/model", Some(self.models().iter().map(|(n, _)| *n).collect::<Vec<_>>())),
            ("/think", Some(handler::THINKS.to_vec())),
            ("/provider", Some(vec!["anthropic", "vercel", "llama"])),
            ("/incognito", None),
            ("/yolo", None),
            ("/reload", None),
            ("/reauth", None),
        ]
    }
}

pub trait Provider {
    const NAME: &str;
    const SYMBOL: &str;
    const SYSTEM: Option<&str>;
    const DEFAULT: &str;
    const MINI: &str;
    const MODELS: &[(&str, &str)];

    fn get(renderer: Renderer) -> Result<Self> where Self: Sized + for<'a> Deserialize<'a> {
        Self::load().or_else(|_| Self::setup(renderer))
    }

    fn setup(renderer: Renderer) -> Result<Self> where Self: Sized;
    fn ensure(&mut self, renderer: Renderer) -> Result<()>;
    fn add_headers(&mut self, req: Request) -> Request;

    fn api(&self) -> String;
    fn provider_options() -> Option<Value>;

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
