# Release notes guide

For each release, describe the changes since the previous tag and list the exact
download filenames, supported architectures and minimum OS versions. Include the
following notice in every release that provides an ad hoc signed, unnotarized
macOS app. Update it if the signing policy changes.

## Before building any release

Run `npm run audit:deps`. It checks the npm and Rust packages for known security flaws. It needs `cargo install cargo-audit --locked` once. Update a flagged package, or record in `src-tauri/.cargo/audit.toml` why it does not affect VoiceReader. Do this first, because an update means testing and building again.

## v0.3.1 (published 2026-12-25)

[v0.3.1](https://github.com/mingzhe93/screen_reader_tts/releases/tag/v0.3.1) is published for macOS and Windows, both built from `5d49bc1`. I tested both builds before publishing and they work.

| File | SHA-256 |
|---|---|
| `VoiceReader_0.3.1_x64_portable.zip` | `ca9687324f99b6363e6c15e6c2e26b5eb6b182b23a58dbdb91de192fe278df7e` |
| `VoiceReader_0.3.1_macos_arm64_portable.zip` | `eff211c28cc22245d7832b3af4854518dee146c20c2a7992f91652e6cb54483a` |

The tools qualification of the five models was run on Windows only; it is still to do on a Mac.

Checklist for this release, on each artifact:

- **Update from v0.3.0 with existing data:** the Models page asks for the new llama.cpp engine; the old engine folder goes after the install, and an old E4B or 12B goes after its new file is downloaded.
- **Assistant:** Chat, an image, Voice with the 0.5 s pause, and the 80% notice. Try E2B, E4B and one large model.
- **Tools:** ask the time here and in another city; read a page; search. Both the menu and the Voice status show the time tool.
- **macOS:** build there, then run the Rust tests and the tools qualification.
- Repeat the general checklist below.

Release notes (the published page adds the macOS first-launch notice below):

```
- New Assistant models: Gemma 4 E2B, 26B A4B and Inkling 2 Mini
- Smaller Gemma 4 E4B and 12B files (needs a new download)
- Removed MiniCPM-V and MiMo-V2.6
- Updated llama.cpp to v1.2.0 (install it from Models)
- Security: fixed a Windows flaw that let the Python tool read some files outside its sandbox
- New Time tool: the current time here or in another city
- Web pages are read more completely, including non-English encodings
- Search failures now say why, with a short pause after DuckDuckGo refuses
- "Latest" searches use the current year
- Automatic turn detection waits a little longer before replying
- Notice when a chat is 80% full
- Model file checks show progress and can be cancelled

Downloads:
- Windows x64: VoiceReader_0.3.1_x64_portable.zip
- macOS 14+ (Apple Silicon): VoiceReader_0.3.1_macos_arm64_portable.zip
```

## v0.3.0 (published) and the general checklist (updated 2026-10-22)

The v0.3.0 source: I have tested and accepted the current macOS Assistant/tools, thinking transcript and UI. I have since tested these additions on Windows and they work (2026-10-20). The Mac and Windows results are separate sign-offs; repeat each on the release artifact. v0.3.0 is published for macOS and Windows; the Windows zip was re-packaged with `notices/` before upload. The rest of this section is the record of what was checked, and the checklist to repeat.

Release notes should cover the optional app-managed llama.cpp/model downloads; Chat, images and spoken conversations; experimental automatic turn detection; optional search/page/weather/Python tools; separate Chat/Voice switches and Assistant-page tool settings; thinking budgets/collapsed Voice reasoning; and decimal “point” wording in the default Voice prompt. Mention the privacy boundary: local inference, but enabled internet tools send their own requests to providers. Runtime plugins/chat-created tools are planning only.

Keep `package.json` as the version source and run `node scripts/sync-version.js` before building. Check the desktop, both lockfile app entries and Full engine metadata all show the new version; do not rewrite archived benchmark records or old testing ZIP names. Preserve generated versioned asset names and list their exact names in the release.

### Assistant checks before publishing each platform artifact

- Install/load/eject the pinned backend and a model; check the device, memory estimate and diagnostics. Test Chat, image input, dictation, Voice, automatic sending and interruption using the [Assistant checklist](assistant/README.md).
- Exercise each tool separately, All tools, partial selections and Chat/Voice independence. Weather/search alone must not install Python. Verify the Python download/delete/reinstall path, error recovery and Stop/New chat/Eject during tool work. Use [tools.md](assistant/tools.md) for the specific failure cases; macOS acceptance does not imply every edge case was checked individually.
- Check the compiled-in tool dependency notices and downloaded backend/model/runtime licences in the extracted artifact. The macOS bundle includes `notices/assistant-tools.txt`; the Windows portable packager now copies `notices/` next to the exe (2026-10-20; it copied only `binaries/` before, so the 0.3.0 Windows zip built earlier has no notices). Re-package it with `python scripts/package_portable.py --variant base`, or rebuild with `npm run desktop:build:base:portable`, and check that `notices/assistant-tools.txt` is in the zip.
- Windows was built and tested on a real Windows machine (2026-10-20). Keep this as a checklist for each release: the Job Object, process probes, Vulkan/CPU fallback, file locking, microphone/TTS and packaged runtime paths. A live Brave key test also passed (2026-10-20).
- Keep existing TTS/transcription/selection/toolbar regression checks. Retain the macOS first-launch notice below in every Mac release.

## First launch on macOS

VoiceReader is free to use. The macOS app is ad hoc signed, but is not Developer ID
signed or notarized by Apple, so macOS may show **“VoiceReader.app Not Opened”** or
**“Apple could not verify VoiceReader.app is free of malware.”**

If you downloaded VoiceReader from this repository's GitHub release and want to open it:

1. Click **Done** in the warning.
2. Open **System Settings → Privacy & Security**.
3. Scroll to the **Security** section and click **Open Anyway** for VoiceReader.
4. Authenticate if prompted, then confirm **Open**.

This creates an exception for this copy of VoiceReader. A later downloaded version
may require the same steps again. Keep Gatekeeper enabled; there is no need to
disable macOS security protections globally.

[Apple's instructions for opening an app from an unidentified developer](https://support.apple.com/en-us/102445).

## Other macOS notes to include

- Grant Accessibility access to the current app to read highlighted text. The
  default hotkey is Ctrl+Shift+S; keep the source app focused when pressing it.
- Grant Microphone access if you want to record for transcription.
- State the Audio8 compute support of the artifact being released. From v0.2.3, the standard Base build uses
  CPU autoregressive generation plus native WebGPU/Metal FP32 decoding on Apple
  Silicon. Auto benchmarks it against CPU; GPU and CPU are also selectable. Intel
  remains CPU-only. v0.2.2 used CPU on macOS. See [METAL.md](METAL.md).

## Before uploading

The standard macOS portable command validates required assets and app/runtime
architectures, ad hoc signs the complete assembled app, verifies the signature,
then creates the ZIP. For Apple Silicon, it also requires the WebGPU plugin and
validated decoder graphs. No separate preview build or manual signing step is
needed:

```sh
npm run desktop:build:macos:portable
codesign --verify --deep --strict "src-tauri/target/release/bundle/macos/VoiceReader.app"
```

Verify the signature again on the extracted ZIP's `.app`, test launch, Kyutai and
Audio8 speech, selection capture, speed changes, microphone transcription and
recording/transcript export, and check the portable ZIP's architecture and bundled
runtime/assets. Keep the entire `.app` together.
Test a downloaded copy as well as the local build so first-launch behavior is
covered. An ad hoc signature does not provide an Apple-verified developer
identity or notarization, and does not suppress Gatekeeper's download warning.

For an Apple Silicon release that includes Metal, run the numerical,
streaming and cloning checks in [METAL.md](METAL.md), then compare
speech by ear. Test Auto/GPU/CPU and verify the reported device. Benchmark without
ONNX profiling; give the chip, OS, passage and scope alongside any performance
claim. Decoder speedup is not complete generation speedup, and the buffer graph
in [learnings section 15](learnings.md#15-native-webgpumetal-for-audio8-fp32-fixes-the-decoder-2026-10-10)
is a simulation, not measured uninterrupted 2x playback. Keep the measured scope and remaining follow-ups visible in release notes.
