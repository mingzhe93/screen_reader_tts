//! What the Assistant knows about the model it is talking to, and how requests are written for
//! the server that runs it. See docs/assistant/profiles.md.
//!
//! Prompt assembly (the system message, the tools policy, the history, the tool rounds) is the
//! same for every model and lives in `assistant_tool_loop`. Two things differ between models and
//! servers, and they live here:
//!
//! * a [`ModelProfile`]: facts about one model, such as how its thinking is switched and what
//!   extra guidance its tool use needs. Curated models get theirs from the catalogue;
//!   custom models will get theirs from probing the server and from the user.
//! * a [`Dialect`]: how a request is written for one kind of server (its fields, and how it
//!   counts tokens). Today only llama.cpp's `llama-server`; an OpenAI-compatible endpoint is the
//!   next one.
//!
//! The loop builds OpenAI-shaped messages and tool definitions and hands them to a
//! [`ResolvedModel`], which turns them into the body the server wants.

use reqwest::Client;
use serde_json::{json, Map, Value};

use crate::assistant_catalogue::{CatalogueModel, ThinkingControl};
use crate::assistant_chat::{self as chat, ChatTarget, Sampling};

/// The chat-template variable that switches a model's thinking, and its value either way: a
/// boolean for most families, a word such as `"high"` and `"none"` for effort-based ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ThinkingSwitch {
    pub name: String,
    pub on: Value,
    pub off: Value,
}

impl ThinkingSwitch {
    pub(crate) fn boolean(name: &str) -> Self {
        Self { name: name.to_string(), on: Value::Bool(true), off: Value::Bool(false) }
    }

    pub(crate) fn words(name: &str, on: &str, off: &str) -> Self {
        Self { name: name.to_string(), on: json!(on), off: json!(off) }
    }
}

/// Facts about one model that change how requests are built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelProfile {
    pub id: String,
    /// Tokens one image is assumed to cost when fitting the context.
    pub image_token_estimate: u32,
    /// Sent as `chat_template_kwargs: {<name>: <value>}`. `None` when the template has no such
    /// switch, and then nothing is sent.
    pub thinking: Option<ThinkingSwitch>,
    /// Extra lines appended to the tools policy for a model that needs them to use tools
    /// reliably. Part of the text a qualification report pins.
    pub tools_guidance: String,
    /// The model only uses tools reliably while it thinks, so thinking is on for any turn with
    /// tools, whatever the Think toggle says.
    pub tools_need_thinking: bool,
}

impl ModelProfile {
    pub(crate) fn from_catalogue(model: &CatalogueModel) -> Self {
        Self {
            id: model.id.to_string(),
            image_token_estimate: model.image_token_estimate,
            thinking: Some(match model.thinking {
                ThinkingControl::ChatTemplateKwarg(name) => ThinkingSwitch::boolean(name),
                ThinkingControl::ReasoningEffort { on, off } => ThinkingSwitch::words("reasoning_effort", on, off),
            }),
            tools_guidance: model.tools_guidance.to_string(),
            tools_need_thinking: model.tools_need_thinking,
        }
    }
}

/// How requests are written for one kind of server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// llama.cpp's `llama-server`: OpenAI-compatible chat completions plus its own fields
    /// (`chat_template_kwargs`, `thinking_budget_tokens`, `reasoning_effort`), with exact token
    /// counts from `/apply-template` and `/tokenize`.
    LlamaServer,
}

/// The parts of one chat request that do not depend on the server.
pub(crate) struct ChatParts<'a> {
    /// OpenAI-shaped messages, system message first.
    pub messages: Vec<Value>,
    /// OpenAI-shaped tool definitions; `None` leaves tools out of the request.
    pub tools: Option<&'a Value>,
    pub think: bool,
    /// Longest reasoning in tokens, when thinking.
    pub thinking_budget: Option<u32>,
    pub sampling: Option<Sampling>,
    pub max_tokens: u32,
}

/// A model together with the dialect of the server that runs it.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedModel {
    pub profile: ModelProfile,
    pub dialect: Dialect,
}

impl ResolvedModel {
    pub(crate) fn from_catalogue(model: &CatalogueModel) -> Self {
        Self { profile: ModelProfile::from_catalogue(model), dialect: Dialect::LlamaServer }
    }

    /// A catalogue model by id; `None` for any other id.
    pub(crate) fn for_id(id: &str) -> Option<Self> {
        crate::assistant_catalogue::model_by_id(id).map(Self::from_catalogue)
    }

    pub(crate) fn id(&self) -> &str {
        &self.profile.id
    }

    /// The streaming chat-completions body.
    pub(crate) fn chat_request(&self, parts: ChatParts<'_>) -> Value {
        match self.dialect {
            Dialect::LlamaServer => llama_chat_request(&self.profile, parts),
        }
    }

    /// The request that renders the prompt for counting, and the number of images in it (counted
    /// by estimate, since the server cannot render them as text).
    pub(crate) fn count_request(&self, messages: &[Value], tools: Option<&Value>, think: bool) -> (Value, u32) {
        match self.dialect {
            Dialect::LlamaServer => llama_count_request(&self.profile, messages, tools, think),
        }
    }

    /// The prompt's length in tokens, images included.
    pub(crate) async fn count_tokens(
        &self,
        client: &Client,
        target: &ChatTarget,
        messages: &[Value],
        tools: Option<&Value>,
        think: bool,
    ) -> Result<u32, String> {
        let (body, images) = self.count_request(messages, tools, think);
        match self.dialect {
            Dialect::LlamaServer => llama_count_tokens(client, target, &body, images).await,
        }
    }

    /// A model for tests that need no catalogue entry.
    #[cfg(test)]
    pub(crate) fn fixture(id: &str) -> Self {
        Self {
            profile: ModelProfile {
                id: id.to_string(),
                image_token_estimate: 512,
                thinking: Some(ThinkingSwitch::boolean("enable_thinking")),
                tools_guidance: String::new(),
                tools_need_thinking: false,
            },
            dialect: Dialect::LlamaServer,
        }
    }
}

/// `chat_template_kwargs` with the profile's thinking switch, if it has one.
fn thinking_kwargs(profile: &ModelProfile, think: bool) -> Option<Value> {
    let switch = profile.thinking.as_ref()?;
    let mut kwargs = Map::new();
    kwargs.insert(switch.name.clone(), if think { switch.on.clone() } else { switch.off.clone() });
    Some(Value::Object(kwargs))
}

fn llama_chat_request(profile: &ModelProfile, parts: ChatParts<'_>) -> Value {
    let mut body = json!({"model":"local","messages":parts.messages,"stream":true,"stream_options":{"include_usage":true},"max_tokens":parts.max_tokens});
    if let Some(kwargs) = thinking_kwargs(profile, parts.think) {
        body["chat_template_kwargs"] = kwargs;
    }
    if let Some(tools) = parts.tools {
        body["tools"] = tools.clone();
    }
    if parts.think {
        if let Some(budget) = parts.thinking_budget {
            body["thinking_budget_tokens"] = json!(budget);
        }
    } else {
        body["reasoning_effort"] = json!("none");
    }
    if let Some(sampling) = parts.sampling {
        body["temperature"] = json!(sampling.temperature);
        body["top_p"] = json!(sampling.top_p);
        body["top_k"] = json!(sampling.top_k);
        body["min_p"] = json!(sampling.min_p);
        body["repeat_penalty"] = json!(sampling.repeat_penalty);
    }
    body
}

/// Messages with images replaced by their text parts, and the number of images removed.
fn text_only(messages: &[Value]) -> (Vec<Value>, u32) {
    let mut images = 0;
    let messages = messages
        .iter()
        .cloned()
        .map(|mut message| {
            if let Some(parts) = message.get("content").and_then(Value::as_array) {
                let mut text = vec![];
                for part in parts {
                    if let Some(value) = part.get("text").and_then(Value::as_str) {
                        text.push(value);
                    }
                    if part["type"] == "image_url" {
                        images += 1;
                    }
                }
                message["content"] = json!(text.join("\n"));
            }
            message
        })
        .collect();
    (messages, images)
}

fn llama_count_request(profile: &ModelProfile, messages: &[Value], tools: Option<&Value>, think: bool) -> (Value, u32) {
    let (messages, images) = text_only(messages);
    let mut body = json!({"messages":messages,"add_generation_prompt":true});
    if let Some(kwargs) = thinking_kwargs(profile, think) {
        body["chat_template_kwargs"] = kwargs;
    }
    if let Some(tools) = tools {
        body["tools"] = tools.clone();
    }
    (body, images)
}

/// Renders the prompt with the server's own chat template, then tokenizes it.
async fn llama_count_tokens(client: &Client, target: &ChatTarget, body: &Value, images: u32) -> Result<u32, String> {
    let template = chat::post_json(client, target, "/apply-template", body).await?;
    let prompt = template
        .get("prompt")
        .and_then(Value::as_str)
        .ok_or("The assistant server did not return a prompt to count.")?;
    let tokens = chat::post_json(client, target, "/tokenize", &json!({"content":prompt,"add_special":false})).await?;
    let tokens = tokens
        .get("tokens")
        .and_then(Value::as_array)
        .ok_or("The assistant server did not return a token count.")?
        .len() as u32;
    Ok(tokens.saturating_add(images.saturating_mul(target.image_token_estimate)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(think: bool) -> ChatParts<'static> {
        ChatParts {
            messages: vec![json!({"role":"user","content":"Hi"})],
            tools: None,
            think,
            thinking_budget: Some(512),
            sampling: None,
            max_tokens: 100,
        }
    }

    #[test]
    fn every_catalogue_profile_switches_thinking_with_its_template_variable() {
        for model in crate::assistant_catalogue::models() {
            let resolved = ResolvedModel::from_catalogue(model);
            assert_eq!(resolved.id(), model.id);
            let switch = resolved.profile.thinking.as_ref().unwrap();
            let expected = match model.id {
                "inkling-2-mini" => ThinkingSwitch::words("reasoning_effort", "high", "none"),
                _ => ThinkingSwitch::boolean("enable_thinking"),
            };
            assert_eq!(switch, &expected, "{}", model.id);
            assert_eq!(resolved.profile.tools_guidance, model.tools_guidance);
            assert_eq!(resolved.profile.tools_need_thinking, model.tools_need_thinking);
            assert_eq!(resolved.profile.image_token_estimate, model.image_token_estimate);
        }
        assert!(ResolvedModel::for_id("not-a-model").is_none());
    }

    #[test]
    fn the_profile_decides_which_template_variable_carries_thinking() {
        let mut model = ResolvedModel::fixture("custom");
        model.profile.thinking = Some(ThinkingSwitch::boolean("think"));
        let on = model.chat_request(parts(true));
        assert_eq!(on["chat_template_kwargs"], json!({"think": true}));
        assert_eq!(on["thinking_budget_tokens"], 512);
        let off = model.chat_request(parts(false));
        assert_eq!(off["chat_template_kwargs"], json!({"think": false}));
        assert_eq!(off["reasoning_effort"], "none");
        assert_eq!(model.count_request(&[], None, true).0["chat_template_kwargs"], json!({"think": true}));

        model.profile.thinking = Some(ThinkingSwitch::words("reasoning_effort", "high", "none"));
        assert_eq!(model.chat_request(parts(true))["chat_template_kwargs"], json!({"reasoning_effort": "high"}));
        assert_eq!(model.count_request(&[], None, false).0["chat_template_kwargs"], json!({"reasoning_effort": "none"}));
    }

    #[test]
    fn a_template_without_a_thinking_switch_gets_no_template_variable() {
        let mut model = ResolvedModel::fixture("no-switch");
        model.profile.thinking = None;
        assert!(model.chat_request(parts(true)).get("chat_template_kwargs").is_none());
        assert!(model.count_request(&[], None, false).0.get("chat_template_kwargs").is_none());
    }

    #[test]
    fn images_are_counted_by_estimate_and_left_out_of_the_rendered_text() {
        let model = ResolvedModel::fixture("vision");
        let messages = [json!({"role":"user","content":[
            {"type":"text","text":"What is this?"},
            {"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}},
            {"type":"image_url","image_url":{"url":"data:image/png;base64,BBBB"}},
        ]})];
        let (body, images) = model.count_request(&messages, None, false);
        assert_eq!(images, 2);
        assert_eq!(body["messages"][0]["content"], "What is this?");
    }
}
