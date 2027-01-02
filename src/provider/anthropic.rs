use crate::{agent, utils};
use crate::provider::Provider;
use crate::render::{Renderer, StatusGuard};

use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tiny_http::Response;
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
const SCOPES: &str = "org:create_api_key user:profile user:inference user:sessions:claude_code user:mcp_servers user:file_upload";

const AUTHORIZE_URL: &str = "https://claude.ai/oauth/authorize";
const TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";

const BIND_ADDR: &str = "127.0.0.1:33541";
const REDIRECT_HOST: &str = "http://localhost:33541";
const REDIRECT_PATH: &str = "/callback";

#[derive(Debug, Deserialize, Serialize)]
pub struct Anthropic {
    access: String,
    refresh: String,
    expires: SystemTime,
}

#[derive(Deserialize)]
struct Credentials {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

struct Pkce {
    verifier: String,
    challenge: String,
    state: String,
}

impl Pkce {
    fn generate() -> Self {
        let verifier = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());

        let hash = Sha256::digest(verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(hash);

        let state = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());

        Self { verifier, challenge, state }
    }
}

impl Provider for Anthropic {
    const NAME: &str = "anthropic";
    const SYMBOL: &str = "\x1b[38;5;173m\x1b[0m";
    const SYSTEM: Option<&str> = Some("You are Claude Code, Anthropic's official CLI for Claude.");

    fn api(&self) -> String {
        "https://api.anthropic.com/v1/messages?beta=true".to_string()
    }
    fn models(&self) -> Vec<(String, String)> {
        vec![
            ("haiku-5-5".to_string(), "claude-haiku-5-5".to_string()),
            ("sonnet-5-6".to_string(), "claude-sonnet-5-6".to_string()),
            ("opus-5-6".to_string(), "claude-opus-5-6".to_string()),
            ("fable-5-2".to_string(), "claude-fable-5-2".to_string()),
        ]
    }
    fn default(&self) -> String {
        "claude-sonnet-5-6".to_string()
    }
    fn mini(&self) -> String {
        "claude-haiku-5-5".to_string()
    }

    fn setup(renderer: Renderer) -> Result<Self> {
        Self::from_login(renderer)
    }

    fn ensure(&mut self, renderer: Renderer) -> Result<()> {
        if self.expires <= SystemTime::now() {
            if let Ok(loaded) = Self::load() && loaded.expires > SystemTime::now() {
                *self = loaded;
            } else {
                self.refresh(renderer)?;
                let _ = self.save();
            }
        }

        Ok(())
    }

    fn add_headers(&self, req: RequestBuilder<WithBody>) -> RequestBuilder<WithBody> {
        req
            .header("Authorization", format!("Bearer {}", self.access))
            .header("Anthropic-Version", "2023-06-01")
            .header("Anthropic-Beta", "claude-code-20250219,oauth-2025-04-20")
            .header("Content-Type", "application/json")
            .header("User-Agent", "claude-cli/2.1.290")
            .header("X-App", "cli")
    }
}

impl Anthropic {
    fn from_login(renderer: Renderer) -> Result<Self> {
        let redirect_url = format!("{REDIRECT_HOST}{REDIRECT_PATH}");
        let pkce = Pkce::generate();

        let params = [
            ("code", "true"),
            ("client_id", CLIENT_ID),
            ("response_type", "code"),
            ("redirect_uri", &redirect_url),
            ("scope", SCOPES),
            ("code_challenge", &pkce.challenge),
            ("code_challenge_method", "S256"),
            ("state", &pkce.state)
        ];

        let query = params
            .into_iter()
            .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
            .collect::<Vec<_>>()
            .join("&");

        let server = tiny_http::Server::http(BIND_ADDR).unwrap();

        let auth_url = format!("{AUTHORIZE_URL}?{query}");

        renderer.write_line(&format!("opening browser, or go to {auth_url}"));

        let _guard = StatusGuard::new(renderer.clone());
        renderer.set_status(Some("waiting on auth"));

        let _ = Command::new("open").arg(&auth_url).status();

        let code = loop {
            let deadline = Instant::now() + Duration::from_secs(120);
            let req = loop {
                if agent::INTERRUPTED.load(Ordering::SeqCst) {
                    bail!("callback interrupted");
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    bail!("timed out waiting for callback");
                }

                if let Ok(Some(req)) = server.recv_timeout(left.min(Duration::from_millis(100))) {
                    break req;
                }
            };

            if req.url().starts_with(REDIRECT_PATH) {
                let url = req.url().to_string();
                let Some((_, query)) = url.split_once('?') else {
                    continue;
                };

                let mut code = None;
                let mut state = None;

                for pair in query.split('&') {
                    let Some((k, v)) = pair.split_once('=') else {
                        continue;
                    };

                    match k {
                        "code" => code = Some(v.to_string()),
                        "state" => state = Some(v.to_string()),
                        _ => {}
                    }
                }

                let code = code.filter(|_| state == Some(pkce.state.clone())).context("query params mismatch")?;
                let _ = req.respond(Response::from_string("registered with quasi ✓"));

                break code;
            }

            let _ = req.respond(Response::empty(404));
        };

        let config = Self::from_auth_code(&code, &pkce)?;
        let _ = config.save();

        renderer.write_check("registered token");

        Ok(config)
    }

    fn refresh(&mut self, renderer: Renderer) -> Result<()> {
        let _guard = StatusGuard::new(renderer.clone());
        renderer.set_status(Some("refreshing token"));

        let body = json!({
            "grant_type": "refresh_token",
            "client_id": CLIENT_ID,
            "refresh_token": &self.refresh,
        }).to_string();

        let resp = utils::http().post(TOKEN_URL)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(body)?;

        let json = resp.into_body().read_to_string()?;
        *self = Self::from_api(&json)?;

        renderer.write_line("");
        renderer.write_check("refreshed token");

        Ok(())
    }

    fn from_auth_code(code: &str, pkce: &Pkce) -> Result<Self> {
        let redirect_url = format!("{REDIRECT_HOST}{REDIRECT_PATH}");

        let body = json!({
            "grant_type": "authorization_code",
            "client_id": CLIENT_ID,
            "code": &code,
            "state": &pkce.state,
            "redirect_uri": &redirect_url,
            "code_verifier": &pkce.verifier,
        }).to_string();

        let resp = utils::http().post(TOKEN_URL)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(body)?;

        let json = resp.into_body().read_to_string()?;
        Self::from_api(&json)
    }

    fn from_api(json: &str) -> Result<Self> {
        let creds: Credentials = serde_json::from_str(json)
            .with_context(|| format!("failed to parse {}", json.trim()))?;

        Ok(Self {
            access: creds.access_token,
            refresh: creds.refresh_token,
            expires: SystemTime::now() + Duration::from_secs(creds.expires_in),
        })
    }
}
