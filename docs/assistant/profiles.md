# Model profiles and dialects (`assistant_profile.rs`)

Status on 2026-10-23: phase 1 is implemented and changes no behaviour. The plan for custom
models and API endpoints is below and is not built. Decision record: [DECISIONS.md](../DECISIONS.md).

## Why

The Assistant began with four curated models, each hard-coded in the catalogue and in the tool
loop. I want to support custom models that run on llama.cpp next, and hosted APIs later. Before
that, what differs between models and between servers needs one place, and prompt assembly
needs a test that fails when it changes by accident.

## Where the prompt is assembled

Rust does not render the chat template. It builds OpenAI-shaped messages (a list of JSON
objects, like `list[dict]` in Python) and posts them to `llama-server`, which was started with
`--jinja`. The server applies the Jinja template stored in the model's GGUF, which is what
`tokenizer.apply_chat_template(messages, tools=..., add_generation_prompt=True,
enable_thinking=...)` does in Hugging Face, and parses the model's reply back into `content`,
`reasoning_content` and `tool_calls`. The app calls `/apply-template` and `/tokenize` only to
count tokens.

```python
messages = [system] + older_turns + current_turn
while True:                                   # fit()
    n = count_tokens(messages, tools)         # POST /apply-template, then /tokenize
    if n + reserve <= ctx: break
    drop_oldest_turn() or halve_oldest_tool_result() or disable_tools()
reply = post("/v1/chat/completions", {messages, tools, chat_template_kwargs, ...}, stream=True)
if reply.tool_calls:                          # run(): loop again
    messages += [assistant(tool_calls)] + [tool(result) for each call]
```

| What | Where |
|---|---|
| Default system prompts (Chat, Voice) | `DEFAULT_CHAT_PROMPT`, `DEFAULT_VOICE_PROMPT` in `assistant_chat.rs` |
| One message from the page, and its OpenAI form | `ChatMessage`, `wire_message` in `assistant_chat.rs` |
| Turn entry point | `start()` in `assistant_tool_loop.rs` |
| System message: prompt, date, tools policy, model guidance, enabled tools | `add_turn_context` in `assistant_tool_loop.rs` |
| Message list: system, older turns, this turn | `Context` in `assistant_tool_loop.rs` |
| Fitting to the context | `fit` in `assistant_tool_loop.rs` (see [context.md](context.md)) |
| Tool rounds and recovery | `run()`, `Completion::assistant_message`, `Context::force_final` |
| Tools policy text, tool schemas, history note | `prompt_at`, `ToolSpec::definition`, `history_note` in `assistant_tools.rs` |
| What differs per model and server | `assistant_profile.rs` (this document) |

The history lives in the page: it sends plain `role/text/images` for earlier turns (an earlier
answer is the final text plus a note such as `(Tools used: web_search; sources: [1] example.com)`),
and Rust rebuilds a fresh message list each turn. Earlier tool calls, tool results and reasoning
are never replayed. Within a turn, each round appends the assistant message (content,
`reasoning_content`, `tool_calls`) and one `role: "tool"` message per call.

What the model sees for one tool turn, rendered by the Gemma 4 E2B template with thinking on
(`/apply-template`; Gemma 4 12B's template renders the same conversation identically):

```
<|turn>system
<|think|>
You are a helpful assistant… Today's date: … App tools policy… <|tool>declaration:get_weather{…}<tool|><turn|>
<|turn>user
Hi there<turn|>
<|turn>model
Hello! How can I help?<turn|>
<|turn>user
What's the weather in Paris?<turn|>
<|turn>model
<|channel>thought
The user wants Paris weather…
<channel|><|tool_call>call:get_weather{city:<|"|>Paris<|"|>}<tool_call|><|tool_response>response:get_weather{value:<|"|>Paris: high 19 C…<|"|>}<tool_response|><|channel>thought
```

The thinking switch and the tool declarations both sit in the system turn, and the assistant's
role is `model`. Other families differ a lot (MiMo wrote `<tool_call><function=…>` XML). The
server only parses a model's call syntax when the request carries `tools`, which is why a
request without them can return a raw call as text (see [tools.md](tools.md)).

## The system message

`add_turn_context` builds it as the user's prompt (or the default), then "Today's date: …".
With tools on it adds the tools policy (`prompt_at`, whose wording the qualification hashes
pin), then the model's `tools_guidance`, then a line naming the enabled tools. There is no time
of day anywhere (decision of 2026-10-23): a small model that sees it keeps talking about it,
and the system message must not change within a day or the server cannot reuse its cached
history. The prompt knows the date and the time zone, not the time.

## What is shared and what is per model

The loop is shared by every model: the message list, fitting, the tool rounds, recovery notices,
holding back call text, the search circuit breaker. These guard against any model and stay in
`assistant_tool_loop.rs`.

Two things are per model or per server and live in `assistant_profile.rs`:

* **`ModelProfile`**: facts about one model. Today `id`, `image_token_estimate`,
  `thinking` (a `ThinkingSwitch`: the chat-template variable that switches thinking and its
  value for on and off, such as `enable_thinking` true/false for Gemma or `reasoning_effort`
  "high"/"none" for Inkling; `None` if the template
  has no switch), `tools_guidance` and `tools_need_thinking`. Curated models get theirs from the
  catalogue (`ModelProfile::from_catalogue`).
* **`Dialect`**: how a request is written for one kind of server. Today only `LlamaServer`:
  OpenAI-compatible chat completions plus `chat_template_kwargs`, `thinking_budget_tokens` and
  `reasoning_effort`, with exact token counts from `/apply-template` and `/tokenize`.

`ResolvedModel` pairs them. The loop hands it OpenAI-shaped messages and tool definitions
(`ChatParts`), and it returns the request body (`chat_request`) or counts tokens
(`count_tokens`, `count_request`). `start` receives it in `TurnOptions.model`; both the Chat and
Voice commands resolve it after the turn is admitted, from the loaded model's id.

This was the decision, with its alternatives:

* **Chosen: keep OpenAI-shaped messages, add a profile and a dialect.** The OpenAI chat format
  is what llama-server, OpenRouter, OpenAI, Ollama and LM Studio accept, so one internal format
  covers most targets. Easy to reverse.
* **Deferred: a typed internal conversation with per-provider serializers** for Anthropic and
  Gemini natively (signed reasoning blocks must be sent back during tool use there). More code,
  touches the whole loop, hard to reverse. Revisit when a compatibility endpoint proves
  insufficient.
* **Rejected: render templates in Rust and call raw `/completion`.** It would give exact bytes
  but lose llama.cpp's per-template tool-call and reasoning parsers and its image handling,
  which we would have to rebuild per model.

## The safety net

`request_bodies_match_the_golden_file` (in `assistant_tool_loop.rs`) builds, for each catalogue
model, Chat and Voice, thinking on and off, and no tools, all tools and one tool, the system
message, the chat request body and a hash of the token-counting body, and compares them with
`src-tauri/tests-data/tools/golden-requests.json` (36 cases). A change to prompt assembly, tool
schemas or request fields fails it. If the change is intended, rewrite the file with
`VR_WRITE_GOLDEN=1 cargo test --features build-base --lib request_bodies_match`, and requalify
the models, since the prompt hashes in the tools reports change as well.

The phase 1 refactor was checked this way: the file was recorded before it, the test passed
after it, and the E2B qualification (about 25 s) gave the same scores with identical pins.

## Discovering what a custom model needs (design, not built)

The profile of a custom model cannot come from a hand-written catalogue entry. It is resolved in
layers, strongest first: what the user set for that model, a curated catalogue entry (a model I
qualified), what probing the server shows, then safe defaults (no tools, no thinking switch).

For a model running on llama.cpp most of it can be read, not guessed:

| Question | How to find out | Cost |
|---|---|---|
| Tools, tool calls, system role supported by the template | `/props` → `chat_template_caps` (`supports_tools`, `supports_tool_calls`, `supports_system_role`, …) | free |
| Vision | `/props` → `modalities`, or `/v1/models` → `architecture.input_modalities` (needs the projector loaded) | free |
| Trained context length, parameters, file size | `/v1/models` → `meta.n_ctx_train`, `n_params`, `size` | free |
| Sampling the publisher recommends | `/props` → `default_generation_settings.params` (E2B reports temperature 1.0, top_k 64, the Gemma card's values) | free |
| Does thinking have a switch, and what is it called | find `enable_thinking` or similar in the template text, then **render with the switch true and false through `/apply-template` and compare**: a difference proves the variable does something | free, no inference |
| Does the model think by default | does the rendered prompt end with an open thinking tag | free |
| Does it write tool calls in a form the server parses | send one tiny request with `tools` (Paris weather) and check for structured `tool_calls`; text containing `CALL_MARKERS` in `content` means it does not (verified on E2B: it returns a structured call) | one short generation |
| Does it use tools reliably | run the 12-case qualification as a self-test (25 s for E2B on this machine; minutes on a slow one) | minutes |
| What guidance it needs | cannot be discovered; it needs trial (guidance on/off in the self-test) or a hint table keyed by architecture | trial |

A model that passes none of the checks stays usable for chat with tools shown as unverified, with
the reliability warning that exists today.

For hosted APIs the same layers apply with different sources: a model-list endpoint where one
exists (OpenRouter's lists context length, supported parameters and input modalities, from my
general knowledge and to be verified when built; OpenAI's lists ids only), and fields the user
enters. Token counting becomes an estimate corrected by the `usage` each response reports, with
a retry that drops the oldest turn when the provider says the context is too long. A "verified"
flag cannot be pinned to a hosted model, which can change without notice.

## Phases

1. **Done (2026-10-23): profile and dialect for the catalogue models.** No behaviour change; the
   golden file proves it. Also: the time of day left the prompt, and a finished turn reports
   how full the context is ([context.md](context.md)).
2. **Custom GGUF models on llama.cpp.** Add a model from a file or Hugging Face (weights plus
   projector). Resolve the profile from `/props` and `/v1/models` as in the table, detect the
   thinking switch by rendering, probe tool calls, offer the self-test, and let the user override
   every field. Store per-model profiles. Remove the catalogue-only lookups in the commands.
3. **OpenAI-compatible endpoints** (base URL, key, model id). A second `Dialect`: different
   fields, estimated counting, its own handling of reasoning. The streaming parser in the loop
   assumes llama-server's event shape and needs a hook. Needs a decision on key storage and a
   privacy notice, because conversation text and web-tool results would leave the computer.
4. **Later:** native Anthropic and Gemini through a typed conversation, if needed.

Open requirements: which hosted route first (OpenRouter alone exposes several vendors through
one OpenAI-compatible endpoint); whether each hosted model needs an explicit opt-in; whether an
unverified custom model gets tools with the warning (today's behaviour) or only after it passes
the self-test.
