# Assistant (v0.3.1) handover

> v0.3.1 (2026-12-24) changes the models, the engine and the tools; see the last sections of [tools.md](tools.md). The status below is the history of v0.3.0.

Status on 2026-10-19: Steps 1–5 of the Assistant plan are committed in `5e62732`, and I have tested the Assistant working on macOS. The next tools phase is implemented in the working tree; see [tools.md](tools.md) for its contracts, measurements and remaining checks. The app version is now `0.3.0`, in release preparation. I have since tested Windows compilation and runtime on my Windows machine (2026-10-20) and it works; the existing Assistant gaps remain. I have tested and accepted the current Chat/Voice tools, reasoning transcript, controls and UI polish on macOS. The targeted edge-case checklist remains separate validation work.

Read these in order:

1. [The plan](../v0.3.0_assistant_plan.md): every product and technical decision, with the ones accepted on an AI recommendation marked *(AI-recommended)*.
2. This file: what exists, how to build and test it, and what to check first.
3. The area docs:
   - [backend.md](backend.md): downloads, llama-server lifecycle, run record, Windows Job Object.
   - [chat.md](chat.md): the streaming bridge and context fitting.
   - [tools.md](tools.md): tool rounds, per-tool modules/settings, optional Python, internet permissions, thinking and voice fillers.
   - [tool-plugins-plan.md](tool-plugins-plan.md): future runtime plugins and chat-created tools; planning only.
   - [ui.md](ui.md): the page layout, panel, safe Markdown, images, Models page.
   - [voice-input.md](voice-input.md): the microphone session and turn order.
   - [turn-detection.md](turn-detection.md): VAD and Smart Turn, with parity results.
   - [phrases.md](phrases.md): the phrase buffer and speakable filter.
   - [conversation.md](conversation.md): voice mode rules and manual checks.

## What exists

**Assistant page** (sidebar group "Assist"; Base build only), laid out like LM Studio:
- A top bar: model picker (installed models), status pill, Load/Eject, a **Chat | Voice** switch, and the settings-panel toggle.
- The conversation fills the page; the composer is pinned at the bottom.
- A collapsible right panel:
  - context length (8K–256K, capped at each model's trained limit) with an estimated memory fit;
  - the **Chat** and **Voice** system prompts (saved by Rust in the app settings file);
  - independent Chat and Voice thinking controls and limits;
  - temperature, plus advanced sampling, defaulting to each model's published recommended values and stored per model;
  - in voice mode, the experimental auto-send toggle.

**Chat:**
- Answers stream as Markdown that never becomes HTML.
- Reasoning is collapsed and never spoken. Current-turn tool rounds retain it; earlier turns do not.
- Stop, Speak (read-aloud), Copy, and up to 4 images per message.
- **Push-to-talk** (hold, or click to toggle) transcribes into the composer; you press Send.

**Voice mode:**
- A large talk button and a transcript pane. Enabled reasoning streams into a collapsed Thinking accordion and is never spoken or kept in later history.
- Release to send; the answer is spoken phrase by phrase while it streams, with the Voice prompt and thinking off by default.
- Pressing during an answer interrupts it; history keeps only what was heard, then `[interrupted by user]`.
- A finished transcript that arrives while a newer turn is recording is joined to it (plan §7.2, F7).
- Read-aloud preempts a voice answer.
- A stall watchdog recovers from stuck playback.
- **Auto-send (experimental):** Silero VAD plus Smart Turn v3.2 ends the turn when you stop talking. Its model files (about 11 MB) download the first time it is switched on.

**Tools:** optional web search, allowed-page reading, weather and isolated standard-library Python in chat and voice. Each mode has its own wrench Tools menu, off by default, with All tools and per-tool switches. Expand a tool here for its settings, provider/key or optional Python download. Tool activity and sources appear in the transcript; Voice thinking appears in a collapsed accordion when enabled. See [tools.md](tools.md).

**Models page**, in three groups:
- **Text to speech:** Kyutai (bundled), Audio8 (Download/Delete).
- **Speech recognition:** Transcription (Download/Delete).
- **Assistant:** the llama.cpp backend install, plus the five models, each with Download, Cancel and Delete, a Memory tooltip, a fit dot and a **Recommended** badge from hardware detection.

**Settings → Assistant diagnostics:** backend paths, server state, PID/port/uptime, the server log, Check devices (`--list-devices`) and Copy. The API key never appears.

**Backend safety:**
- Pinned and hash-verified downloads, with staged installs.
- llama-server listens on loopback only and requires an API key.
- Orphan cleanup with the owner's PID and a cross-process load lock.
- A Windows Job Object.
- The microphone and Transcribe share the one ASR slot: starting a transcription closes the Assistant's microphone, and the microphone refuses to open while a transcription runs.

## Where the code is

| Area | Files |
|---|---|
| Backend, catalogue, hardware | `src-tauri/src/assistant_backend.rs`, `src-tauri/src/assistant_catalogue.rs`, `download_verified_file` in `src-tauri/src/model_download.rs` |
| Chat bridge | `src-tauri/src/assistant_chat.rs` (validation/registry) and `assistant_tool_loop.rs` (wire messages, fitting, SSE, rounds) |
| Tool policy/network/Python | `assistant_tools.rs`, per-tool modules/registry in `assistant_tools/`, `assistant_tools_network.rs`, `assistant_sandbox.rs`; `src/assistant-tools.ts` and per-tool settings/registry in `src/tools/` |
| Glue, prompts, dropped images | `src-tauri/src/assistant_commands.rs` |
| Microphone session | `src-tauri/src/assistant_voice.rs` (capture thread with in-band turn boundaries, ASR worker); `InputStream` in `src-tauri/src/audio_capture.rs` |
| Turn detection | `src-tauri/src/assistant_turn.rs` (Silero VAD, Smart Turn, Whisper log-mel); runs inside the capture thread; fixtures in `src-tauri/tests-data/smart_turn/`; reference generator `scripts/smart_turn_reference.py` |
| Spoken answers | `src-tauri/src/assistant_phrases.rs` (phrase buffer), `src-tauri/src/assistant_conversation.rs` (answer → phrases → speech, backpressure), `AssistantSpeechJob` in `src-tauri/src/voicereader_core.rs` |
| Microphone and model commands | `assistant_mic_*`, `delete_audio8_model` and `delete_asr_model` in `src-tauri/src/voicereader_core.rs` (with `app_command_handler()` and the setup and exit wiring) |
| Player feedback | `src/player.ts` (streaming policy, phrase acknowledgements), `reportAssistantPlayback` and `PHRASE_DONE` handling in `src/main.ts` |
| Page | `src/assistant.ts`, `assistant-voice.ts`, `assistant-turns.ts` (pure turn-taking logic), `assistant-mic.ts`, `assistant-models-page.ts`, `assistant-diagnostics.ts`, `assistant-format.ts`, `assistant-hardware.ts`, `assistant-sampling.ts`, `assistant-prompts.ts`, `assistant-dom.ts`, `assistant-markdown.ts`, `assistant-images.ts`, `confirm-button.ts` |
| Tests | Rust unit tests in each module (see [tools.md](tools.md) for the latest results; ignored checks need real models or runtime assets); `npm run test:assistant`, `test:assistant-fit`, `test:assistant-voice`, `test:assistant-tools`, `test:player` |
| Dependencies | `sha2`, `realfft` (all platforms), `libc` (macOS), extra `windows-sys` features (Windows), plus Base-only Wasmtime/WASI, scraper, chrono and ZIP extraction for tools. No new npm dependencies. |

Data lives under `<engine data dir>/assistant` (backend, models, turn-detection models in `turn/`, run record). In a debug build that is `tts-engine/.data/assistant`; in a release build it is `%LOCALAPPDATA%\com.voicereader.desktop\data\assistant` on Windows and `~/Library/Application Support/com.voicereader.desktop/data/assistant` on macOS. Deleting that folder resets the Assistant completely.

## Build and test on Windows

Prerequisites are the ones in the repository [README](../../README.md) (Rust, Node, CMake via `winget install --id Kitware.CMake -e`, and the Visual Studio C++ build tools).

```powershell
npm install
npm run assets:fetch
cd src-tauri
cargo build --features build-base
```

**This build compiles and works on Windows** (tested 2026-10-20). The `#[cfg(target_os = "windows")]` blocks in `assistant_backend.rs` (Job Object, `OpenProcess` / `QueryFullProcessImageNameW` / `TerminateProcess`, `tar.exe`, `CREATE_NO_WINDOW`) were written against `windows-sys` 0.59. If a later change breaks them, fix compile errors only inside those blocks, and keep the behaviour described in [backend.md](backend.md).

Then run the automated tests. All should pass; the network and end-to-end tests are `#[ignore]` and are covered next.

```powershell
cargo test --features build-base assistant_
cargo test --features build-base model_download::
cd ..
npm run test:assistant
npm run test:player
npx tsc --noEmit
```

Real end-to-end test of the backend, without the UI (downloads 32 MB plus about 1.8 GB for the small model):

```powershell
cd src-tauri
$env:VOICEREADER_ASSISTANT_TEST_ROOT = "$env:TEMP\va-assistant"
cargo test --features build-base assistant_backend::tests::assistant_install_into_test_root -- --ignored --nocapture
cargo test --features build-base assistant_backend::tests::assistant_end_to_end -- --ignored --nocapture
```

Expected: both hashes match, the server reports build 11718, `/health` returns 200, the device label names your GPU (for example "Vulkan: NVIDIA GeForce RTX 5090") and unload closes the port.

Then run the app with `npm run desktop:dev` and work through the manual checks.

## Manual checks on Windows, in priority order

I have tested the Assistant on Windows and it works (2026-10-20). This list stays as the regression checklist for each Windows build.

Each check is described in detail in the area doc named.

1. **Backend install and load** ([backend.md](backend.md)): install from the page, download the small model, and confirm it loads and the pill shows a Vulkan device.
2. **CPU fallback** ([backend.md](backend.md)): hide the GPU, as described there, and confirm the model still loads, on CPU.
3. **Job Object** ([backend.md](backend.md)): with a model loaded, end VoiceReader in Task Manager. `llama-server.exe` must disappear too.
4. **Second instance** ([backend.md](backend.md)): start a second VoiceReader while the first has a model loaded. The second must say the Assistant is in use in another window, and the first must keep working.
5. **Orphan cleanup** ([backend.md](backend.md)): if the Job Object fails, kill VoiceReader and start it again. The leftover server must be stopped on the next load.
6. **SmartScreen/Defender** ([backend.md](backend.md)): note whether the downloaded `llama-server.exe` is blocked or delayed.
7. **Chat** ([ui.md](ui.md)): Think on and off, Stop, the too-long-message error (paste a very long text at 8K context), Speak, Copy, New chat.
8. **Model management:** delete each kind of model from the Models page and confirm the refusals above. On Windows in particular, delete Audio8 after using it and then switching Read aloud to Kyutai. Windows locks open files, so this checks that the runtime was really released.
9. **Diagnostics:** Settings → Assistant diagnostics → Check devices should list the Vulkan GPU. If the model runs on CPU, this is the first place to look.
10. **Images** ([ui.md](ui.md)): attach, paste, and drop a file from Explorer. Drops go through Tauri's `tauri://file-drop` and the `assistant_read_dropped_image` command.
11. **Hostile output** ([ui.md](ui.md)): ask the model to repeat `<img src=x onerror=alert(1)>` and a `javascript:` link verbatim. Both must appear as text, and nothing may run.
12. **Device label** ([backend.md](backend.md)): the Vulkan and CPU log patterns were reconstructed, not observed. If the pill says "Unknown device", copy the server log lines that name the device into a test and fix `device_label`.

What has been verified on macOS (M2 Max):
- The backend end-to-end test passed ("Metal: Apple M2 Max").
- With the pinned b11718 server and the small model, run with the app's arguments:
  - `/apply-template` returns `{"prompt": ...}` and `/tokenize` returns `{"tokens": [...]}`, the shapes `assistant_chat.rs` expects;
  - with thinking on, reasoning streams as `reasoning_content`;
  - with `reasoning_effort: "none"` and `enable_thinking: false`, no reasoning arrives;
  - an image sent as a PNG data URL is understood (a 64×64 test image used about 80 prompt tokens);
  - requests without the API key get 401.

I have since tested and accepted the Assistant and tools in the real macOS app, including Chat, Voice, thinking display and the current controls. Automated and model qualification evidence is in [tools.md](tools.md). I have since tested it on Windows too, and it works (2026-10-20).

## Model management, memory estimates and diagnostics (added after Step 1)

- **Models page.** Audio8 and Transcription have a **Delete** button once downloaded. The Assistant group installs the backend and downloads, cancels and deletes the models (the Assistant page manages only the optional Python tool runtime; model/backend downloads stay on Models). Delete needs two separate clicks at least 0.5 s apart (a double-click does nothing); the first arms the button for 4 s.
- **When a delete is refused.**
  - Audio8: while it downloads, while it is the selected Read aloud model (switch to Kyutai first), or while a read-aloud job still holds it.
  - Transcription: while it downloads, or while any transcription, including a voice-clip one, is running. The ASR job slot is held during the delete.
  - Assistant: see [backend.md](backend.md).
  - Only `<models>/<org>/<repo>` (or `assistant/models/<id>/`) is removed, never through a symlink. An empty publisher folder is removed too.
- **Memory estimates.** Hover the **Memory** badge on an Assistant model for the estimate at 32K context. The figures come from llama-server's own buffer report at 8K and 32K on Windows (RTX 5090, Vulkan). The current model files have not been measured on a Mac; the earlier E4B and 12B files needed about the same there as here. Weights, KV cache, compute buffers and the projector's worst case are included, split into GPU and host memory:

| Model | GPU (VRAM) | System RAM | Total | Source |
|---|---|---|---|---|
| Gemma 4 E2B | 2.9 GB | 1.8 GB | 4.7 GB | measured on Windows/Vulkan (2026-10-22); the per-layer embedding tables (1.8 GB) stay in RAM |
| Gemma 4 E4B QAT | 4.2 GB | 1.9 GB | 6.1 GB | measured 2026-12-24 (7.2 GB before QAT); the per-layer embedding tables stay in RAM |
| Gemma 4 12B QAT | 7.7 GB | 0.6 GB | 8.3 GB | measured 2026-12-24 (9.1 GB before QAT) |
| Gemma 4 26B A4B QAT | 15.6 GB | 0.4 GB | 16.0 GB | measured 2026-12-24 |
| Inkling 2 Mini | 18.2 GB | 0.6 GB | 18.7 GB | measured 2026-12-24 |

  By this accounting E2B needs about three quarters of E4B's memory. About 1.8 GB of it is a memory-mapped embedding table that is mostly never loaded, so the real resident memory is lower: see [the footprint measurements](tools.md#reducing-the-memory-footprint-for-cpu-and-weaker-devices-2026-10-22). It was not measured on a Mac or a phone. The coefficients live in `assistant_catalogue.rs` (`MemoryEstimate`, linear in context). The panel's fit verdict and the Models page's dot and Recommended badge use them with the detected RAM and GPUs. The Recommended badge only considers measured models that are marked recommendable: all five are measured, and Inkling is not recommendable. On Windows the GPU/RAM split matches the server log's `buffer size` lines (E2B: 1,482 MiB of weights on the GPU and 1,804 MiB CPU-mapped).
- **Context lengths.** The gear panel offers 8K to 256K. Options above the selected model's trained limit (Gemma 4 E4B: 128K) are disabled with a tooltip. A stored setting above the limit loads at the limit, and the panel says so.
- **Settings → Assistant diagnostics (llama.cpp):** backend version, package, binary path, Assistant folder, server state, model, context, device, PID, port and uptime, plus the server log (the last one is kept after the server stops). There are **Check devices** (`llama-server --list-devices`, handy for checking that Vulkan sees the GPU on Windows) and **Copy** buttons. The API key never appears.

## Step 5 measurements (macOS, M2 Max, llama-server b11718)

- **Memory:** the table above, at 8K and 32K context.
- **Image cost:** a 1024×768 image (the page downscales to at most 1024 px) costs 338 tokens on Gemma 4 E4B and 12B (329 on MiniCPM, which has since been removed from the catalogue). `image_token_estimate` is 512, with margin; E2B has not been measured separately. MiniCPM's `-4x` projector cost 1,273 tokens for the same image, so a "fine detail" option of that kind remains a possibility for later.
- **Constrained profile** (CPU only, 4 threads, 4K context, a short question): first token after 0.07 / 0.38 / 0.76 s, decoding at 90 / 21 / 12 tokens per second (MiniCPM / E4B / 12B; MiniCPM has since been removed). On Metal: 0.03 / 0.44 / 0.21 s and 138 / 58 / 29 tokens per second. The M2 Max CPU is much faster than typical friends-and-family laptops, so treat these as a lower bound.
- **Voice input:** release-to-final-text latency of 270–410 ms on 6 threads (325–506 ms on 4); [voice-input.md](voice-input.md).
- **Turn detection:** Smart Turn in 21 ms per call (2 threads, release build), VAD in 0.09 ms per 32 ms frame; [turn-detection.md](turn-detection.md).
- **Hardware detection:** RAM from the OS, GPUs from `llama-server --list-devices`. The recommended tier is the largest model that passes the memory rule at 32K (50% of RAM on unified memory, CPU-only or integrated graphics; GPU memory minus 1 GB, plus RAM, on a discrete GPU).

## Decisions made during implementation (please review)

These came up while building Step 1 and are not in the plan's decision list:

- **llama-server runs with `-lv 4`.** At the default verbosity, build b11718 prints no device or offload lines, so the device label could never be found. Level 4 adds about 26 log lines per request, and logs no prompt text. The log is kept in memory only (last ~500 lines).
- **Run-record refinement.** If the recorded server process is gone, or its PID now belongs to another program, the record is discarded even when the recorded owner PID is alive. That PID may have been reused after a crash.
- **Windows stop is immediate** (`TerminateProcess`). macOS sends SIGTERM, then SIGKILL after 3 s.
- **Chat history alternates strictly.** An exchange whose answer failed is left out entirely, so two user messages never follow each other; some chat templates reject that. An answer ended by Stop is kept with `[stopped by user]`.
- **Desktop file drops** are read in Rust from the dropped path (PNG, JPEG or WebP by file signature, at most 25 MB). Transcribe already uses Tauri's native file drop, so it stays on.
- **The context size is chosen by the page** (32K default) and validated in Rust (512 to 1,048,576 tokens).
- **`sha2` is optimised in debug builds** (`[profile.dev.package.sha2]` in `Cargo.toml`). Unoptimised hashing took 75 s for the 1.8 GB model and 4.6 s optimised, which matters when testing with `npm run desktop:dev`.
- **Proc macros and build scripts are not stripped in release builds** (`[profile.release.build-override] strip = false`). With Xcode 27 (`ld-27037`, macOS 27.0.1), Cargo's default release stripping left some proc-macro dylibs with a "mis-aligned LINKEDIT string pool" that dyld refused to load, and rustc reported this as `can't find crate for ...`. The app binary is still stripped. This is a macOS toolchain issue; it should not affect Windows.
- **The command list** is built with an `app_commands!` macro, so the Base build can add the Assistant commands while the deprecated Full build still compiles (`cargo check --features build-full` passes).

## Cross-model review of the Step 1 code (2026-10-18)

The code was written by Claude agents: Opus for the backend, Sonnet for the chat bridge and the page, Opus for integration. Codex `gpt-6.1-sol` (`xhigh`) then reviewed it read-only. It reported 12 findings. Each was checked against the source; 11 were accepted and fixed with tests, and 1 was rejected:

| Finding | Fix |
|---|---|
| F1: an existing file of the right size counted as verified | The existing target is hashed before it is skipped; a mismatch is deleted and downloaded again |
| F2: staging cleanup could follow a symlinked directory | Root, `backend`, staging, `extract` and the final dir must not be symlinks |
| F3: closing the main window skipped the Assistant shutdown (Tauri's `exit` ends the process directly) | `shutdown_assistant` also runs on the window-close path |
| F4: the run record was deleted without checking ownership | A record is removed only when it names this process and the server it stopped |
| F5: two instances could both pass admission | Cross-process lock on `run/load.lock` from reading the record to writing it |
| F7: the API key could go through a system proxy | Loopback clients use `no_proxy()` |
| F8: a dropped device file such as `/dev/zero` was read without end | Only regular files are read, capped at 25 MB |
| F9: Cancel could not interrupt a download waiting for headers | The cancel flag is polled every 250 ms while waiting |
| F10: Stop during token counting left the counting requests running | Cancellation covers context fitting |
| F11: a late start response could clear a draft typed after New chat | Start responses from an earlier conversation are ignored |
| F12: parallel attaches could exceed 4 images | The remaining room is rechecked after decoding |
| F6 (rejected): PID reuse by another copy of the same llama-server | Only VoiceReader starts that binary from its own data folder, every start rewrites the record, and F5's lock serialises those writes |

A Codex re-review of the fixes confirmed F1–F5, F7–F9 and F12. It found no lock inversion and saw that the file lock is released before the `/health` wait. It found three more ordering issues, all fixed with tests or type-checked changes. These three fixes have not been re-reviewed.

| Finding | Fix |
|---|---|
| R1: Stop could reach Rust before the start command registered the request, so the cancel was lost | `cancel_chat` remembers up to 64 early-cancelled ids; a later `start_chat` for one sends `done(stopped)` and starts nothing |
| R2: New chat could wipe a draft typed while its cancel was pending | New chat resets the page first, then awaits the cancel |
| R3: an image dropped before New chat could attach to the new conversation | Drops are tied to the conversation they started in |

## Cross-model review of the voice pipeline (2026-10-19)

Codex reviewed the Steps 2–4 Rust code and the player changes. Of 11 findings, 10 were accepted and fixed and 1 was rejected:

| Finding | Fix |
|---|---|
| F1: automatic turn ends were judged on a lagging copy of the audio, so newer speech could land in the older turn | The detector now runs **inside the capture thread** and judges each block before it is routed; a test checks exact block boundaries |
| F2: a phrase arrives in several chunks, so it was acknowledged early and twice | Rust sends `PHRASE_DONE` after each phrase; only that marks where the phrase ends |
| F3: "consumed" counts samples fed into the stretcher, slightly ahead of what is heard | A phrase counts as heard 0.2 s after its last sample is consumed |
| F4: Skip reported skipped phrases as heard | Skip drops pending phrase marks |
| F5: interrupting after synthesis finished left queued audio playing | A late cancel sends `JOB_CANCELED` for that answer's playback job |
| F6: a microphone still opening could outlive a close or an error | A generation counter; an open that loses the race closes what it opened |
| F7: a disable during an enable's model load was overridden | A generation counter; the newest call wins |
| F8: a detector failure left a dead detector behind | The capture stage drops it and reports `assistant:mic-auto-failed`; push-to-talk keeps working |
| F9: an unbounded detector queue | Gone with F1 (no separate queue) |
| F11: a long streamed digit run was rescanned quadratically | Only runs of up to 3 digits (possible list numbers) wait for more text |
| F10 (rejected): unbounded pending model text during backpressure | Bounded by the answer's `max_tokens`, so at most about 1 MB even at 256K context |

Switching auto-send off now **pauses** the detector instead of unloading it, so the models load once per microphone session.

## Known gaps

- The former `0.3.0-testing` version was unsuitable for Python packaging and numeric installer versions. Release preparation now uses `0.3.0` across desktop, lockfiles and Full engine metadata. This removes that version-format issue; it does not validate the Windows build.
- Version 0.3.0 has the same app identifier (`com.voicereader.desktop`) as v0.2.3, so both share settings and downloaded models. Its `.app` is also named `VoiceReader.app`, so unzip it in a different folder from the working one.

- The chat stream has no stall timeout. A server that stops sending without closing the connection waits until Stop.
- The API key is on llama-server's command line, so other processes of the same user can see it. The server only listens on loopback.
- The app-wide CSP is still `null`. The Markdown renderer is the protection against model-generated HTML; tightening the CSP is a separate follow-up (plan §3.2).

- Smart Turn cut off a real breath at the old 300 ms `pause_ms` (2026-10-22), so the default is now 500 ms (1000 ms was tried and felt unresponsive). Every turn waits at least that long after you stop. A longer pause on a sentence that sounds complete can still be cut off: the synthetic `cut_off` clip still ends at p 0.86. If that happens with real voices, raise `complete_threshold` (0.9 would hold that clip, but the `long` clip ends at p 0.91, so 0.9 is close to the edge). The knobs are in `assistant_turn.rs`.
- Loudspeakers can leak the end of a spoken answer into the next turn's pre-roll (300 ms push-to-talk, 800 ms auto). There is no echo cancellation; use headphones, or lower the pre-roll.
- At 2× speed, a short first phrase followed by more than 5 s of model silence could be reported as a playback stall ([conversation.md](conversation.md)).
- The memory-fit rule leaves out the separate allowance for ASR and TTS (about 1.3 GB while transcribing).

## Next steps

**v0.3.0 is published.** Every Chat and Voice system prompt carries today's date (and, with tools on, the time zone). Changes since the release (not released yet): the catalogue is Gemma 4 E2B, E4B, 12B and 26B A4B plus Inkling 2 Mini, on llama.cpp v1.2.0 ([evidence](tools.md#five-models-on-llamacpp-v120-2026-12-24)); Smart Turn waits 0.5 s; the hash check after a download reports progress and can be cancelled; the time of day is gone from the prompt; models have a profile and a dialect ([profiles.md](profiles.md)); a chat shows a notice at 80% of the context ([context.md](context.md)). See [tools.md](tools.md#gemma-4-e2b-and-the-three-model-catalogue-2026-10-22) and [DECISIONS.md](../DECISIONS.md).

**v0.3.1 candidates** (not started):
- **Page fetching rework**, which also covers the review items left open: trimming pasted URLs, HTML extraction (`header`, `form`, the first `main`/`article`, empty pages) and non-UTF-8 charsets.
- **"Latest" searches use the wrong year.** In macOS testing Gemma 4 12B searched for "newest small language models … 2024" with the 2026 date in its tools policy. Check whether the new date line in the system prompt fixes it; if not, add a policy line (changing the pinned policy wording means requalifying the Gemma models).
- **Context compaction:** summarise the turns about to be dropped instead of forgetting them; plan and risks in [context.md](context.md). Older tool results summarised while idle (plan §11) belongs with it.
- **A `get_time` tool.** The prompt has the date but not the time of day, so "what time is it" is answered from nothing. A tool with a time-zone argument would fix that without putting the time back in the prompt.
- A generated notices file for every crate the app links; sandbox behaviour tests that run by default.
- **From the MiMo live test (2026-10-20), details in [tools.md](tools.md#live-test-findings-and-the-minicpm-and-mimo-work-2026-10-20):** the raw-tool-call answer, the search retry loop, the empty Python output and MiMo's qualification are fixed. Still open:
  - Search failures are indistinguishable (offline, blocked, changed page) and there is no back-off after one.
  - Formatting adherence (Markdown, decimal wording) is now counted for the saved harness answers (see [tools.md](tools.md#formatting-adherence-in-the-recorded-voice-answers)), but not for long free-form answers. Check whether a saved Voice prompt is the new default.
  - Decided: MiniCPM and MiMo are removed from the catalogue (2026-10-22). An in-app way to delete their leftover files is not needed: only I had downloaded them.
  - The 2026-10-20 and 2026-10-22 qualification evidence was produced on Windows. I ran the app on the Mac and it seems to work, but the qualification tests have not been re-run there.

1. **macOS accepted:** I have finished the current app testing and UI review. Keep [conversation.md](conversation.md) and [tools.md](tools.md) as regression checklists; this is not a claim that every rare failure case was exercised individually.
2. Commit the remaining tools/docs/version work when ready; the base Assistant is already committed in `5e62732`.
3. **On Windows:** done (2026-10-20): I built and tested v0.3.0 and it works, and the published zip was re-packaged with the licence notices. Repeat the checks above, the tools/runtime packaging checks and the voice tests on each release artifact. A live Brave key check has also passed (2026-10-20).
4. **For v0.4.0:** the Assistant upgrade (saved chats, files, customizable tools), still being discussed in [next-assistant-plan.md](next-assistant-plan.md). **On hold:** custom GGUF models on the same llama.cpp backend (weights plus projector), with their profile read from the server and overridable: phase 2 in [profiles.md](profiles.md). **Later, not a priority:** bring-your-own API keys for hosted models (OpenRouter, OpenAI, Claude, Gemini and similar), phase 3 there; both are shown as "planned" on the Models page. Also: tighten the CSP; per-model tuning of Smart Turn thresholds with real voices.
