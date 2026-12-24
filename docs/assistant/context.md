# Context management

Status on 2026-10-23: fitting and the "getting long" notice are implemented. Compaction is
planned. How requests are built is in [profiles.md](profiles.md).

## Today

The context length is the llama-server `-c` value, chosen in the panel (8K to 256K, 32K by
default). Every turn is fitted to it before it is sent (`fit` in `assistant_tool_loop.rs`):

* The prompt is rendered with the model's template and counted exactly (`/apply-template`, then
  `/tokenize`), with tool definitions while tools are on and an estimate per image.
* Room is kept for the answer: 8,192 tokens when thinking, 2,048 when not, never more than a
  quarter of the context.
* When the prompt plus that room does not fit, whole turns are dropped **oldest first** (a user
  message with the replies after it). The system message is never dropped, so it stays at the top
  of the conversation however long the chat gets, and the current user message is never dropped.
* If that is not enough, the oldest tool result in the current turn is halved (and tools are
  switched off for the rest of the turn), then tools are switched off, and only then does the
  turn fail with "This message is too long for the current context".
* The page is told how many earlier messages were left out and says so under the answer ("2 older
  messages no longer fit and were left out").

So the rolling window already exists and it pins the system message. It counts tokens, not
pairs: turns differ a lot in size, and tokens are what the window limits. A cap on the number of
turns kept (the last N pairs) could be added as a setting if quality, not size, becomes the
reason to forget old turns.

What a model is never given on a later turn: earlier tool calls, their results and its earlier
reasoning. Only the question, the final answer and a one-line note of the tools used.

## The "getting long" notice (2026-10-23)

When the conversation takes 80% of the context length, the page shows a notice: *This chat is
getting long (82% full). Please start a new chat for a better experience: long chats may become
less accurate.* (Voice says "conversation".) With a 32,000-token context that starts at 25,600
tokens.

* **Where it is counted.** At the end of a finished turn, Rust counts what the next turn will
  start with: the system message, the older turns, this turn's question and its final answer with
  the tools-used note, and the tool definitions if tools are on. It sends it in the turn
  metadata as `context: {tokens, ctx_size}` (`carried_context` in `assistant_tool_loop.rs`). This
  turn's tool results and reasoning are not counted because they are not carried over. An
  estimate in the page from `completion_tokens` would count reasoning that is never replayed and
  warn too early.
* **Cost.** One more render and tokenize at the end of the turn, a few tens of milliseconds, with
  a 3 s limit. If it fails or times out the turn still completes, with no count and no notice.
  A stopped or failed turn sends no count and the page keeps the earlier one.
* **In the page.** `src/assistant-context.ts` decides: 80% or more shows the notice. A count made
  under another context length does not apply, so reloading the model with a larger window hides
  it. New chat clears it. Chat shows it above the composer, Voice above the transcript.
  Tests: `npm run test:assistant-context`, the Voice check in `test:assistant-tools`, and the
  Rust tests `a_finished_turn_reports_what_the_next_turn_starts_with` and
  `a_stopped_turn_reports_no_context_use`.
* **Limits.** An interrupted Voice answer is stored cut short, so the count can be slightly
  high. The notice is a single level; there is no second warning near 100%, where older messages
  start to be left out.

## Roadmap: compaction

Dropping the oldest turns forgets them. Compaction would instead summarise the turns about to be
dropped, so the model keeps the gist. Not built; this is the plan and its risks.

* **Trigger.** After a turn, when the conversation passes about 70 to 80% and the oldest turns
  would be evicted next. Do it while idle, never in front of a waiting user (§11 of the tools
  plan already lists idle-time summarising).
* **Method.** Ask the loaded model, thinking off and a low temperature, to summarise the oldest
  turns in a few hundred tokens, keeping names, numbers, decisions and open tasks. Store the
  result as one message directly after the system message ("Earlier in this conversation: …"),
  and remove the turns it replaces. The page still shows the whole transcript and marks what was
  summarised.
* **Cost.** The summary changes the start of the prompt, so the server re-reads the whole
  history once, and the summary itself costs a generation. Both are worth it only a few times per
  long chat.
* **Risks.** Small models summarise badly: they drop numbers and invent details. A wrong summary
  is worse than forgetting, because the model trusts it. Tool results are already gone from
  history, so only the conversation text is summarised. A summary must be visible to the user and
  deletable.
* **Order of work.** First see how often people reach the 80% notice. Then prototype on E4B and
  12B with scripted conversations that contain facts to retain, and measure how many survive.
  Ship it opt-in, and only for models where that measurement is good.
* **Alternatives.** Truncation plus the notice (today). Keeping the first user message pinned as
  the task statement. Retrieval over old turns with an embedding model, which is heavy for a
  desktop app and not justified yet.
