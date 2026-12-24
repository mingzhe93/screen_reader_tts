# The Assistant in v0.4.0: direction and open questions

Status on 2026-12-24: **a discussion record. Nothing here is decided in detail or built.** The
Assistant upgrade is for v0.4.0. The 0.3.x versions keep a simple assistant and get fixes only.

## Direction

A private helper for things I would not paste into ChatGPT: simple questions, searches, and
summarising or rewriting sensitive emails and documents, typed or spoken. Everything stays on the
computer except the web requests I allow. It does not compete with the large models or their apps.

Later it may do basic multi-step work, such as reading emails, preparing documents and slides, or
helping with personal finances, for people and small businesses who do not want to upload their data.

**Not now:**

- **MCP.** Too hard for most people to understand and use.
- **RAG** (indexing and embedding files). It is hard to set the right expectations for users.
- "Ask about a transcript" and custom GGUF models stay paused.

## What I agreed is worth having

| Area | Today | Wanted |
|---|---|---|
| Conversations | One per mode, in memory, lost on close | Saved list, rename, search, delete |
| Fixing a turn | Copy | Edit and resend, regenerate, continue |
| Input | Text, dictation, up to 4 images | Also PDF, text and code files |
| Instructions | One system prompt per mode | Named assistants or projects |
| Tools | 5 built in | Customizable tools, with approval |
| Output | Markdown | Code highlighting, a side panel for long documents |

## Proposals not yet accepted (AI-recommended)

1. **Saved tasks** instead of separate "named assistants" and "customizable tools": a name,
   instructions, the tools it may use and optional files.
2. **Guard the way out.** In a chat with a private file or email, the model could put its contents
   in a web search. Internet tools should be off there, or show the exact text and ask.
3. **Fixed steps, not a free agent:** read, draft, show, approve, save.
4. **Order:** saved chats, editing, files and the guard; then saved tasks and Word/slides output;
   then spreadsheets; an inbox connection last, if people ask for it.

## Feasibility for one maintainer

| Goal | View |
|---|---|
| Saved chats, editing, code highlighting | Straightforward |
| Files without RAG | Feasible. About 35 pages fit at 32K context, and the app must say when a file does not. Scanned PDFs are harder |
| Word documents and slides | Feasible if the model writes the content and the app fills a fixed template |
| Finances from CSV or Excel | Feasible if Python does the maths and the app shows its result. In a test E2B got the right total from Python and then said a different number |
| Inbox connection | Hardest. Google treats [any IMAP use of Gmail as a restricted scope](https://support.google.com/cloud/answer/13464325?hl=en) that needs verification. Pasted or saved emails come first |
| Open-ended agent | Not reliable enough on these models |

From [Hermes](https://github.com/NousResearch/hermes-agent), the ideas worth borrowing are reusable
skills and search across past chats. From
[DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness), permission levels and a log of
every action. Neither is a base to build on: DeepSeek Harness is a preview that announces breaking
changes, and Hermes is far wider than this app needs.

## What the code needs first

- **A conversation store.** The page holds the conversation and sends all of it with each message.
  History, editing and saved tasks all need it on disk. SQLite is the likely choice.
- **A content security policy.** It is `null` today. Set one before showing files.
- **Care with every new tool.** Adding `get_time` alone made the two smallest models ask needless
  questions until their instructions were tuned. Test how many tools each model can handle.

## Open questions

1. Who comes first: me, friends and family, or small business owners?
2. What computers do they have? Documents probably need the 12B, about 8.3 GiB of memory.
3. Which one task should work really well first: email and document rewriting, slides or finances?
4. Are chats saved by default, and Voice conversations too?
5. In a chat with private files, are internet tools off, or does the app ask each time?
