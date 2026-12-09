use crate::agent;
use crate::provider::Prov;
use crate::render::{self, Renderer, StatusGuard};
use crate::tools::Tool;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, bail};
use minreq::ResponseLazy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Serialize)]
pub struct Body {
    pub model: String,
    pub max_tokens: u32,
    pub stream: bool,
    pub system: Vec<Content>,
    pub tools: Value,
    pub messages: Vec<Message>,
    pub thinking: Thinking,
    pub output_config: OutputConfig,
    #[serde(skip_serializing_if = "Option::is_none", rename = "providerOptions")]
    pub provider_options: Option<Value>,
}

impl Body {
    pub fn add_cache(mut self) -> Self {
        for msg in self.messages.iter_mut().rev() {
            if matches!(msg.role, Role::User) {
                let Some(last) = msg.content.last_mut() else {
                    continue;
                };

                match last {
                    Content::Text { cache_control, .. } | Content::ToolResult { cache_control, .. } => {
                        *cache_control = Some(CacheControl {
                            kind: "ephemeral".to_string(),
                            ttl: "1h".to_string(),
                        });
                        break;
                    }
                    _ => {}
                }
            }
        }
        self
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Thinking {
    #[serde(rename = "type")]
    pub kind: String,
    pub display: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OutputConfig {
    pub effort: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Content>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_control: Option<CacheControl>,
    },
    Image { source: FileSource },
    Document { source: FileSource },
    Thinking {
        thinking: String,
        #[serde(default)]
        signature: String,
    },
    RedactedThinking { data: String },
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: HashMap<String, Value>,
    },
    ToolResult {
        tool_use_id: String,
        content: StrContent,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_control: Option<CacheControl>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum StrContent {
    Str(String),
    Content(Vec<Content>),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CacheControl {
    #[serde(rename = "type")]
    kind: String,
    ttl: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileSource {
    #[serde(rename = "type")]
    pub kind: String,
    pub media_type: String,
    pub data: String,
}

pub fn req(body: &Body, provider: &mut Prov, tools: &[Tool], renderer: Renderer) -> Result<Response> {
    provider.ensure(renderer.clone())?;

    let _guard = StatusGuard::new(renderer.clone());
    renderer.set_status(Some("contacting"));

    let json = serde_json::to_string(body)?;
    let resp = provider.add_headers(minreq::post(provider.api()))
        .with_header("Accept", "text/event-stream")
        .with_body(json)
        .send_lazy()?;

    let status = resp.status_code;
    if !(200..300).contains(&status) {
        let mut reader = BufReader::new(resp);

        let mut line = Vec::new();
        reader.read_to_end(&mut line)?;
        let msg = String::from_utf8_lossy(&line);

        let error = serde_json::from_str::<Value>(&msg)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or_else(|| msg.to_string());

        bail!("api status {status}: \"{error}\"");
    }

    handle_resp(resp, tools, renderer)
}

pub fn complete(
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    provider: &mut Prov,
    renderer: Renderer,
) -> Result<String> {
    provider.ensure(renderer.clone())?;

    let sys = if let Some(psys) = provider.system() {
        json!([
            { "type": "text", "text": psys },
            { "type": "text", "text": system },
        ])
    } else {
        json!(system)
    };

    let json = json!({
        "model": model,
        "max_tokens": max_tokens,
        "thinking": { "type": "disabled" },
        "system": sys,
        "messages": [{ "role": "user", "content": user }],
    }).to_string();

    let resp = provider.add_headers(minreq::post(provider.api()))
        .with_header("Accept", "application/json")
        .with_body(json)
        .send()?;

    serde_json::from_str::<Value>(resp.as_str()?)?
        .pointer("/content/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .context("invalid complete response")
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    ContentBlockStart { content_block: Content },
    ContentBlockDelta { index: u32, delta: ContentDelta },
    MessageDelta {
        delta: MessageDelta,
        usage: Usage,
    },
    ContentBlockStop,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ContentDelta {
    TextDelta {
        #[serde(rename = "text")]
        delta: String,
    },
    ThinkingDelta {
        #[serde(rename = "thinking")]
        delta: String,
    },
    SignatureDelta {
        #[serde(rename = "signature")]
        delta: String,
    },
    InputJsonDelta {
        #[serde(rename = "partial_json")]
        delta: String,
    },
}

#[derive(Debug, Deserialize)]
struct MessageDelta {
    stop_reason: StopReason,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Interrupt, // custom
    #[serde(other)]
    Unknown,
}

#[derive(Debug)]
pub struct Response {
    pub content: Vec<Content>,
    pub stop_reason: StopReason,
    pub usage: Usage,
}

#[derive(Copy, Clone, Debug, Default, Deserialize, Serialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u32,
    #[serde(default)]
    pub cache_creation_input_tokens: u32,
    #[serde(default)]
    pub cache_read_input_tokens: u32,
    #[serde(default)]
    pub output_tokens: u32,
}

fn handle_resp(resp: ResponseLazy, tools: &[Tool], renderer: Renderer) -> Result<Response> {
    let mut reader = BufReader::new(resp);
    let mut content = Vec::new();

    let mut line = Vec::new();
    let mut cur = None;
    let mut json_buf = String::new();

    let (stop_reason, usage) = loop {
        let mut finish = |interrupt: bool| -> Result<()> {
            let out = matches!(cur, Some(Content::Text { .. } | Content::Thinking { .. } | Content::ToolUse { .. }));

            if (!interrupt || !matches!(cur, Some(Content::ToolUse { .. }))) && let Some(mut c) = cur.take() {
                if let Content::ToolUse { name, input, .. } = &mut c {
                    if !json_buf.is_empty() {
                        *input = serde_json::from_str(&json_buf)
                            .with_context(|| format!("failed to parse {json_buf}"))?;
                    }

                    let tool = tools.iter().find(|t| &t.name == name);
                    renderer.write_full(&render::tool(name, tool, input).0);
                }
                content.push(c);
            }

            renderer.set_status(None);
            if out {
                renderer.finish();
            }

            Ok(())
        };

        if agent::INTERRUPTED.load(Ordering::SeqCst) {
            finish(true)?;
            break (StopReason::Interrupt, None);
        }

        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            bail!("stream ended before message end");
        }

        let text = String::from_utf8_lossy(&line);
        let Some(json) = text.strip_prefix("data: ") else {
            continue;
        };

        let event: Event = serde_json::from_str(json)
            .with_context(|| format!("failed to parse {json}"))?;

        match event {
            Event::ContentBlockStart { content_block } => {
                finish(false)?;

                let status = match content_block {
                    Content::Text { .. } => "generating",
                    Content::Thinking { .. } | Content::RedactedThinking { .. } => "pondering",
                    Content::ToolUse { ref name, .. } => &format!("drafting {name}"),
                    _ => "futzing",
                };
                renderer.set_status(Some(status));

                cur = Some(content_block);
                json_buf.clear();
            }
            Event::ContentBlockDelta { index: _index, delta } => { // TODO in theory use index
                match delta {
                    ContentDelta::TextDelta { delta } if let Some(Content::Text { text, .. }) = cur.as_mut() => {
                        *text += &delta;

                        if !delta.trim().is_empty() {
                            renderer.write_full(&render::glow(text));
                        }
                    }
                    ContentDelta::ThinkingDelta { delta } if let Some(Content::Thinking { thinking, .. }) = cur.as_mut() => {
                        *thinking += &delta;

                        if !delta.trim().is_empty() {
                            renderer.write_full(&render::thinking(thinking));
                        }
                    }
                    ContentDelta::SignatureDelta { delta } if let Some(Content::Thinking { signature, .. }) = cur.as_mut() => {
                        *signature += &delta;
                    }
                    ContentDelta::InputJsonDelta { delta } => {
                        json_buf += &delta;

                        if !json_buf.is_empty() && let Some(ref c) = cur && let Content::ToolUse { name, .. } = c && let Some(tool) = tools.iter().find(|t| &t.name == name) {
                            let input = serde_json::from_str(&partial_json_fixer::fix_json(&json_buf))
                                .with_context(|| format!("failed to parse {json_buf}"))?;

                            let (render, fallback) = render::tool(name, Some(tool), &input);
                            if !fallback {
                                renderer.write_full(&render);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::ContentBlockStop => {
                finish(false)?;
            }
            Event::MessageDelta { delta: MessageDelta { stop_reason }, usage } => {
                break (stop_reason, Some(usage));
            }
            Event::Unknown => {}
        }
    };

    Ok(Response {
        content,
        stop_reason,
        usage: usage.unwrap_or_else(Usage::default),
    })
}
