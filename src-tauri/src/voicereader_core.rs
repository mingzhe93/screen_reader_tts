use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Context, Result};
#[cfg(feature = "build-full")]
use std::process::Command;
#[cfg(feature = "build-full")]
use std::process::Stdio;
#[cfg(feature = "build-base")]
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
#[cfg(feature = "build-base")]
use base64::Engine as _;
#[cfg(feature = "build-full")]
use futures_util::StreamExt;
#[cfg(feature = "build-full")]
use rand::{distributions::Alphanumeric, Rng};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, GlobalShortcutManager, Manager, RunEvent, State, WindowBuilder, WindowUrl};
#[cfg(feature = "build-full")]
use tokio::time::{sleep, Duration};
#[cfg(feature = "build-full")]
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
#[cfg(feature = "build-full")]
use tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
#[cfg(feature = "build-full")]
use tokio_tungstenite::tungstenite::http::HeaderValue;
#[cfg(feature = "build-full")]
use tokio_tungstenite::tungstenite::Message;
#[cfg(feature = "build-base")]
use uuid::Uuid;

#[cfg(feature = "build-base")]
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[cfg(feature = "build-base")]
use crate::asr_local::{
    asr_model_dir, asr_models_downloaded, diarizer_model_dir, transcribe_clip, transcribe_file, transcribe_microphone_recorded,
    TranscribeEvent,
    TranscribeSummary, TranscriptTurn, ASR_MODEL_FILES, ASR_REPO, DEFAULT_MAX_SPEAKERS, DIARIZER_MODEL_FILES,
    DIARIZER_REPO, MAX_SPEAKERS_LIMIT, UNKNOWN_SPEAKER,
};
#[cfg(feature = "build-base")]
use crate::audio_capture::list_inputs;
#[cfg(feature = "build-base")]
use crate::audio8_local::{
    audio8_model_dir, gpu_provider_available, is_audio8_model_dir, ComputePreference, LocalAudio8Runtime,
    AUDIO8_MODEL_FILES, AUDIO8_REPO,
};
#[cfg(feature = "build-base")]
use crate::kyutai_local::{LocalJobEndState, LocalKyutaiRuntime};
#[cfg(feature = "build-base")]
use crate::model_download::download_model_files;
use crate::selection::{capture_selected_text_from_active_app, get_foreground_window_title};
#[cfg(feature = "build-base")]
use crate::settings::persist_compute_device;
use crate::settings::{
    is_hotkey_os_reserved, load_saved_compute_device, load_saved_hotkey, normalize_hotkey, persist_hotkey,
    COMPUTE_DEVICE_AUTO, COMPUTE_DEVICE_VALUES, DEFAULT_FALLBACK_HOTKEY,
};

#[cfg(all(feature = "build-full", feature = "build-base"))]
compile_error!("features `build-full` and `build-base` are mutually exclusive");

#[cfg(not(any(feature = "build-full", feature = "build-base")))]
compile_error!("one of `build-full` or `build-base` must be enabled");

const MODEL_CUSTOM: &str = "qwen_custom_voice";
const MODEL_BASE: &str = "qwen_base_clone";
const MODEL_KYUTAI: &str = "kyutai_pocket_tts";
const MODEL_AUDIO8: &str = "audio8_tts_0_1b";
const AUDIO8_DEFAULT_SPEAKER: &str = "default";
/// Size of the files in `AUDIO8_MODEL_FILES`, shown before the download starts.
pub(crate) const AUDIO8_DOWNLOAD_SIZE_BYTES: u64 = 858_086_392;
#[cfg(feature = "build-base")]
static AUDIO8_DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Audio8 runtimes being built. A delete refuses while one is, and a load refuses while a
/// delete (or download) holds `AUDIO8_DOWNLOAD_ACTIVE`: each side raises its own flag
/// before checking the other's, so at least one of them always sees the conflict.
#[cfg(feature = "build-base")]
static AUDIO8_LOADING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The speech-to-text models (multitalker Parakeet and the Nemotron-3 diarizer) share one download.
#[cfg(feature = "build-base")]
const MODEL_ASR: &str = "parakeet_multitalker";
/// Size of the files in `ASR_MODEL_FILES` and `DIARIZER_MODEL_FILES`, shown before the download starts.
const ASR_DOWNLOAD_SIZE_BYTES: u64 = 1_066_840_951;
#[cfg(feature = "build-base")]
static ASR_DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The running transcription: its job id and the flag that stops it.
#[cfg(feature = "build-base")]
static ASR_JOB: Mutex<Option<(String, Arc<AtomicBool>)>> = Mutex::new(None);
/// `ASR_JOB`'s id while the Assistant's microphone session holds the ASR slot (plan §7.1).
#[cfg(feature = "build-base")]
const ASSISTANT_MIC_JOB: &str = "assistant-mic";
/// The Assistant's open microphone session, if any. It holds `ASR_JOB` for its lifetime.
#[cfg(feature = "build-base")]
static ASSISTANT_MIC: Mutex<Option<crate::assistant_voice::VoiceSession>> = Mutex::new(None);
/// Bumped by every close. An open that finishes after a close (or a session error) sees a
/// changed value and closes what it opened instead of publishing it (Codex F6).
#[cfg(feature = "build-base")]
static ASSISTANT_MIC_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Bumped by every change of automatic turn-taking, so an enable still loading its models
/// when a disable arrives does not switch it back on (Codex F7).
#[cfg(feature = "build-base")]
static ASSISTANT_MIC_AUTO_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The microphone generation whose session has a detector installed, if any: switching
/// automatic turn-taking off and on then pauses and resumes it instead of reloading.
#[cfg(feature = "build-base")]
static ASSISTANT_MIC_AUTO_LOADED: Mutex<Option<u64>> = Mutex::new(None);
const QWEN_CUSTOM_REPO: &str = "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice";
const QWEN_BASE_REPO: &str = "Qwen/Qwen3-TTS-12Hz-0.6B-Base";
const KYUTAI_REPO: &str = "Verylicious/pocket-tts-ungated";
#[cfg(feature = "build-full")]
const TERMINAL_EVENTS: [&str; 3] = ["JOB_DONE", "JOB_CANCELED", "JOB_ERROR"];
const TOOLBAR_WINDOW_LABEL: &str = "toolbar";
const TOOLBAR_WINDOW_PATH: &str = "toolbar.html";

#[cfg(feature = "build-full")]
const BUILD_VARIANT: &str = "full";

#[cfg(feature = "build-base")]
const BUILD_VARIANT: &str = "base";

#[derive(Clone)]
struct SharedState {
    inner: Arc<Mutex<EngineState>>,
}

#[derive(Clone)]
struct SpeakSettingsState {
    rate: f32,
    volume: f32,
    chunk_max_chars: u32,
}

struct EngineState {
    child: Option<Child>,
    #[cfg(feature = "build-base")]
    local_kyutai: Option<Arc<Mutex<LocalKyutaiRuntime>>>,
    /// Loaded on first use, because the model is an optional download.
    #[cfg(feature = "build-base")]
    local_audio8: Option<Arc<Mutex<LocalAudio8Runtime>>>,
    /// Where the loaded Audio8 runtime decodes ("cpu", "directml", ...) and how that was
    /// chosen. Kept here so status queries never wait on the runtime while it is speaking.
    #[cfg(feature = "build-base")]
    audio8_device: Option<(String, String)>,
    /// The Compute Device setting: "auto", "gpu" or "cpu".
    compute_device: String,
    #[cfg(feature = "build-base")]
    active_cancel_flag: Option<Arc<AtomicBool>>,
    #[cfg(feature = "build-base")]
    active_rate_steps: Option<Arc<AtomicU32>>,
    token: String,
    base_url: String,
    data_dir: String,
    models_dir: String,
    hf_cache_dir: String,
    selected_voice_id: String,
    selected_model: String,
    selected_qwen_speaker: String,
    selected_kyutai_voice: String,
    hotkey: String,
    speak_settings: SpeakSettingsState,
    last_job_id: Option<String>,
    suppressed_job_ids: HashSet<String>,
    startup_error: Option<String>,
}

impl Default for EngineState {
    fn default() -> Self {
        Self {
            child: None,
            #[cfg(feature = "build-base")]
            local_kyutai: None,
            #[cfg(feature = "build-base")]
            local_audio8: None,
            #[cfg(feature = "build-base")]
            audio8_device: None,
            compute_device: COMPUTE_DEVICE_AUTO.to_string(),
            #[cfg(feature = "build-base")]
            active_cancel_flag: None,
            #[cfg(feature = "build-base")]
            active_rate_steps: None,
            token: String::new(),
            base_url: String::new(),
            data_dir: String::new(),
            models_dir: String::new(),
            hf_cache_dir: String::new(),
            selected_voice_id: "0".to_string(),
            selected_model: MODEL_KYUTAI.to_string(),
            selected_qwen_speaker: "Ryan".to_string(),
            selected_kyutai_voice: "alba".to_string(),
            hotkey: DEFAULT_FALLBACK_HOTKEY.to_string(),
            speak_settings: SpeakSettingsState {
                rate: 1.5,
                volume: 1.0,
                chunk_max_chars: 200,
            },
            last_job_id: None,
            suppressed_job_ids: HashSet::new(),
            startup_error: None,
        }
    }
}

#[derive(Serialize)]
struct ModelOption {
    id: String,
    label: String,
    status: String,
    notes: String,
}

#[derive(Serialize)]
struct SpeakerPreset {
    id: String,
    description: String,
    native_language: String,
}

#[derive(Serialize)]
struct BootstrapPayload {
    hotkey: String,
    selected_voice_id: String,
    selected_model: String,
    selected_speaker: String,
    startup_error: Option<String>,
    build_variant: String,
    qwen_enabled: bool,
    audio8_supported: bool,
    audio8_downloaded: bool,
    models: Vec<ModelOption>,
    preset_speakers: Vec<SpeakerPreset>,
    health: Value,
    voices: Value,
}

#[derive(Serialize)]
struct Audio8ModelStatus {
    supported: bool,
    downloaded: bool,
    loaded: bool,
    model_dir: String,
    repo: String,
    download_size_bytes: u64,
}

#[derive(Serialize)]
struct AsrModelStatus {
    supported: bool,
    downloaded: bool,
    model_dir: String,
    repo: String,
    diarizer_repo: String,
    download_size_bytes: u64,
    default_max_speakers: usize,
    max_speakers_limit: usize,
}

#[derive(Serialize)]
struct TranscribeStartPayload {
    job_id: String,
}

#[derive(Serialize)]
struct ClipTranscriptPayload {
    text: String,
}

#[derive(Serialize)]
struct AudioInputPayload {
    name: String,
    is_default: bool,
}

#[cfg(feature = "build-base")]
#[derive(Serialize, Clone)]
struct TranscriptTurnPayload {
    id: usize,
    speaker: usize,
    /// True for speech from people beyond the speaker limit, who share one label.
    unknown: bool,
    start_secs: f32,
    end_secs: f32,
    text: String,
}

/// One `voicereader:transcript` event. `kind` is "loading", "started", "turn",
/// "progress", "level", "done", "cancelled" or "error".
#[cfg(feature = "build-base")]
#[derive(Serialize, Clone)]
struct TranscriptEventPayload {
    job_id: String,
    kind: String,
    turn: Option<TranscriptTurnPayload>,
    processed_secs: f32,
    total_secs: Option<f32>,
    /// Input loudness from 0 to 1, in "level" events.
    level: f32,
    message: String,
}

#[cfg(feature = "build-base")]
#[derive(Serialize, Clone)]
struct ModelDownloadPayload {
    model: String,
    state: String,
    file: String,
    file_index: usize,
    file_count: usize,
    downloaded_bytes: u64,
    total_bytes: u64,
    message: String,
}

#[derive(Serialize)]
struct EngineRuntimePayload {
    running: bool,
    pid: Option<u32>,
    base_url: String,
    selected_voice_id: String,
    selected_model: String,
    selected_speaker: String,
    /// Display name of the selected model.
    model_label: String,
    /// What the selected model is running on, for example "CPU" or "GPU + CPU". Empty
    /// when unknown (the sidecar build).
    device_label: String,
}

#[derive(Serialize)]
struct ComputeDevicePayload {
    /// The saved setting: "auto", "gpu" or "cpu".
    preference: String,
    /// Whether this build and platform can use a GPU at all.
    gpu_supported: bool,
    /// Whether a model that can use the GPU is currently loaded.
    model_loaded: bool,
    /// Where that model's GPU-capable part is running ("cpu", "directml", ...).
    active_device: Option<String>,
    /// How the active device was chosen.
    note: Option<String>,
}

#[derive(Serialize)]
struct GenericResult {
    ok: bool,
    message: String,
}

#[derive(Serialize)]
struct SpeakRateResult {
    ok: bool,
    message: String,
    rate: f32,
}

#[derive(Serialize)]
struct CloneVoiceResult {
    ok: bool,
    message: String,
    voice_id: String,
}

#[derive(Serialize)]
struct HotkeyResult {
    ok: bool,
    message: String,
    hotkey: String,
}

#[derive(Serialize)]
struct SelectModelResult {
    selected_model: String,
    selected_speaker: String,
    preset_speakers: Vec<SpeakerPreset>,
    applied: bool,
    message: String,
    health: Value,
}

#[derive(Clone, Serialize)]
struct JobStartedPayload {
    job_id: String,
    ws_url: String,
    source: String,
    source_window: String,
    rate: f32,
    /// True when the audio is sent at normal speed and the player applies `rate`.
    rate_applied_by_player: bool,
    /// "assistant" for an Assistant voice answer; read-aloud leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
}

#[derive(Clone, Serialize)]
struct JobCancelRequestedPayload {
    job_id: String,
}

#[derive(Clone, Serialize)]
struct HotkeyUpdatedPayload {
    hotkey: String,
}

#[derive(Clone, Serialize)]
struct RateUpdatedPayload {
    rate: f32,
}

#[derive(Clone, Serialize)]
struct ErrorPayload {
    message: String,
}

#[derive(Deserialize)]
#[cfg(feature = "build-full")]
struct SpeakHttpResponse {
    job_id: String,
    ws_url: String,
}

#[derive(Deserialize)]
#[cfg(feature = "build-full")]
struct CloneVoiceHttpResponse {
    voice_id: String,
}

#[derive(Deserialize)]
#[cfg(feature = "build-full")]
struct VoiceSummaryHttpResponse {
    voice_id: String,
    display_name: String,
}

#[derive(Deserialize)]
struct PrefetchModelsHttpResponse {
    mode: String,
    downloaded: Vec<String>,
    data_dir: String,
    models_dir: String,
    hf_cache_dir: String,
}

#[derive(Serialize)]
struct EngineStoragePathsPayload {
    data_dir: String,
    models_dir: String,
    hf_cache_dir: String,
}

#[derive(Serialize)]
struct PrefetchModelsResult {
    ok: bool,
    message: String,
    mode: String,
    downloaded: Vec<String>,
    data_dir: String,
    models_dir: String,
    hf_cache_dir: String,
}

struct SpeakerPresetRow {
    id: &'static str,
    description: &'static str,
    native_language: &'static str,
}

const QWEN_SPEAKER_PRESETS: [SpeakerPresetRow; 9] = [
    SpeakerPresetRow {
        id: "Vivian",
        description: "Bright, slightly edgy young female voice.",
        native_language: "Chinese",
    },
    SpeakerPresetRow {
        id: "Serena",
        description: "Warm, gentle young female voice.",
        native_language: "Chinese",
    },
    SpeakerPresetRow {
        id: "Uncle_Fu",
        description: "Seasoned male voice with a low, mellow timbre.",
        native_language: "Chinese",
    },
    SpeakerPresetRow {
        id: "Dylan",
        description: "Youthful Beijing male voice with a clear, natural timbre.",
        native_language: "Chinese (Beijing Dialect)",
    },
    SpeakerPresetRow {
        id: "Eric",
        description: "Lively Chengdu male voice with a slightly husky brightness.",
        native_language: "Chinese (Sichuan Dialect)",
    },
    SpeakerPresetRow {
        id: "Ryan",
        description: "Dynamic male voice with strong rhythmic drive.",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "Aiden",
        description: "Sunny American male voice with a clear midrange.",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "Ono_Anna",
        description: "Playful Japanese female voice with a light, nimble timbre.",
        native_language: "Japanese",
    },
    SpeakerPresetRow {
        id: "Sohee",
        description: "Warm Korean female voice with rich emotion.",
        native_language: "Korean",
    },
];

// The first eight ship as precomputed embeddings with the bundled weights. The rest were
// added upstream later (kyutai-labs/pocket-tts README) and are cloned at first use from
// the reference clips fetched by scripts/fetch-kyutai-voices.js. Upstream's non-English
// voices are left out: the bundled weights are English-only.
const KYUTAI_VOICE_PRESETS: [SpeakerPresetRow; 21] = [
    SpeakerPresetRow {
        id: "alba",
        description: "Balanced English male voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "marius",
        description: "Clear English male voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "javert",
        description: "Deep male voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "jean",
        description: "Warm male voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "fantine",
        description: "Soft female voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "cosette",
        description: "Bright female voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "eponine",
        description: "Expressive female voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "azelma",
        description: "Natural female voice (Pocket TTS preset).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "anna",
        description: "Female voice (VCTK speaker p228).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "vera",
        description: "Female voice (VCTK speaker p229).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "mary",
        description: "Female voice (VCTK speaker p333).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "jane",
        description: "Female voice (VCTK speaker p339).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "eve",
        description: "Female voice (VCTK speaker p361).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "caro_davy",
        description: "Female voice (LibriVox reader Caro Davy).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "charles",
        description: "Deep male voice (VCTK speaker p254).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "paul",
        description: "Male voice (VCTK speaker p259).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "george",
        description: "Male voice (VCTK speaker p315).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "michael",
        description: "Male voice (VCTK speaker p360).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "bill_boerst",
        description: "Male voice (LibriVox reader Bill Boerst).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "peter_yearsley",
        description: "Male voice (LibriVox reader Peter Yearsley).",
        native_language: "English",
    },
    SpeakerPresetRow {
        id: "stuart_bell",
        description: "Male voice (LibriVox reader Stuart Bell).",
        native_language: "English",
    },
];

const AUDIO8_VOICE_PRESETS: [SpeakerPresetRow; 1] = [SpeakerPresetRow {
    id: AUDIO8_DEFAULT_SPEAKER,
    description: "Built-in Audio8 reference voice. Clone a voice to use your own.",
    native_language: "Chinese",
}];

/// Every command the pages can invoke. `extra` appends build-specific commands, because
/// `generate_handler!` cannot take individual commands behind `#[cfg]`.
macro_rules! app_commands {
    ($($extra:tt)*) => {
        tauri::generate_handler![
            app_bootstrap,
            engine_health,
            engine_list_voices,
            engine_runtime_status,
            engine_storage_paths,
            prefetch_models,
            audio8_model_status,
            download_audio8_model,
            asr_model_status,
            download_asr_model,
            delete_audio8_model,
            delete_asr_model,
            assistant_mic_open,
            assistant_mic_begin,
            assistant_mic_end,
            assistant_mic_cancel,
            assistant_mic_close,
            transcribe_audio_file,
            cancel_transcription,
            transcribe_microphone_input,
            transcribe_reference_clip,
            list_audio_inputs,
            save_text_file,
            export_recording_transcript,
            get_compute_device,
            set_compute_device,
            restart_engine,
            select_model,
            set_selected_voice,
            clone_voice_from_audio,
            update_saved_voice,
            delete_saved_voice,
            set_preset_speaker,
            set_speak_settings,
            cycle_speak_rate,
            set_hotkey,
            speak_text,
            trigger_read_selection,
            selection_access,
            show_playback_toolbar,
            hide_playback_toolbar,
            cancel_active_job,
            $($extra)*
        ]
    };
}

/// The Base build adds the Assistant's commands (docs/assistant/README.md).
#[cfg(feature = "build-base")]
fn app_command_handler() -> impl Fn(tauri::Invoke) + Send + Sync + 'static {
    app_commands!(
        crate::assistant_backend::assistant_status,
        crate::assistant_backend::assistant_install_backend,
        crate::assistant_backend::assistant_download_model,
        crate::assistant_backend::assistant_cancel_download,
        crate::assistant_backend::assistant_load,
        crate::assistant_backend::assistant_unload,
        crate::assistant_backend::assistant_delete_model,
        crate::assistant_backend::assistant_diagnostics,
        crate::assistant_backend::assistant_list_devices,
        crate::assistant_backend::assistant_hardware,
        crate::assistant_commands::assistant_get_prompts,
        crate::assistant_commands::assistant_set_prompts,
        crate::assistant_conversation::assistant_voice_respond,
        crate::assistant_conversation::assistant_voice_cancel,
        assistant_mic_set_auto,
        crate::assistant_commands::assistant_chat_start,
        crate::assistant_tools::assistant_tools_status,
        crate::assistant_tools::assistant_tools_install,
        crate::assistant_tools::assistant_tools_cancel_install,
        crate::assistant_tools::assistant_tools_delete,
        crate::assistant_tools::assistant_tools_settings,
        crate::assistant_tools::assistant_set_tool_limits,
        crate::assistant_tools::assistant_set_search_key,
        crate::assistant_tools::assistant_test_search_key,
        crate::assistant_tools::assistant_clear_tool_conversation,
        crate::assistant_commands::assistant_chat_cancel,
        crate::assistant_commands::assistant_read_dropped_image,
    )
}

#[cfg(not(feature = "build-base"))]
fn app_command_handler() -> impl Fn(tauri::Invoke) + Send + Sync + 'static {
    app_commands!()
}

pub fn run_app() {
    let state = SharedState {
        inner: Arc::new(Mutex::new(EngineState::default())),
    };

    let app = tauri::Builder::default()
        .manage(state)
        .setup(|app| {
            let handle = app.handle();
            let state = app.state::<SharedState>();
            if let Some(saved_hotkey) = load_saved_hotkey(&handle) {
                if let Ok(mut guard) = state.inner.lock() {
                    guard.hotkey = saved_hotkey;
                }
            }
            if let Some(saved_compute_device) = load_saved_compute_device(&handle) {
                if let Ok(mut guard) = state.inner.lock() {
                    guard.compute_device = saved_compute_device;
                }
            }
            // The Assistant keeps its backend, models and run record beside the other models.
            // Nothing starts here: the server loads only when the Assistant page asks for it.
            #[cfg(feature = "build-base")]
            {
                let assistant_root = resolve_engine_data_dir(&handle, find_engine_root().ok().as_deref())
                    .unwrap_or_else(|err| {
                        eprintln!("Assistant data dir fell back to app data: {err:#}");
                        handle.path_resolver().app_local_data_dir().unwrap_or_else(std::env::temp_dir)
                    })
                    .join("assistant");
                app.manage(crate::assistant_backend::AssistantState::new(assistant_root));
                // The page reports voice-answer playback; synthesis uses it for backpressure.
                app.listen_global("assistant:playback", |event| {
                    crate::assistant_conversation::on_playback_event(event.payload());
                });
            }
            let init_result = tauri::async_runtime::block_on(async {
                initialize_engine_if_needed(&handle, &state.inner).await
            });
            if let Err(err) = init_result {
                let msg = format!("Engine startup failed during setup: {err:#}");
                eprintln!("{msg}");
                if let Ok(mut guard) = state.inner.lock() {
                    guard.startup_error = Some(msg);
                }
            }

            if let Err(err) = register_hotkey(&handle, state.inner.clone()) {
                let msg = format!("Global hotkey registration failed: {err:#}");
                eprintln!("{msg}");
                if let Ok(mut guard) = state.inner.lock() {
                    guard.startup_error = match guard.startup_error.take() {
                        Some(existing) => Some(format!("{existing}\n{msg}")),
                        None => Some(msg),
                    };
                }
            }

            if let Err(err) = create_toolbar_window(&handle) {
                let msg = format!("Toolbar window startup failed: {err:#}");
                eprintln!("{msg}");
                if let Ok(mut guard) = state.inner.lock() {
                    guard.startup_error = match guard.startup_error.take() {
                        Some(existing) => Some(format!("{existing}\n{msg}")),
                        None => Some(msg),
                    };
                }
            }
            Ok(())
        })
        .invoke_handler(app_command_handler())
        .build(tauri::generate_context!())
        .unwrap_or_else(|err| panic!("Failed to build VoiceReader app: {err}"));

    app.run(|app_handle, event| {
        handle_run_event(app_handle, &event);
    });
}

fn create_toolbar_window(app: &AppHandle) -> Result<()> {
    if app.get_window(TOOLBAR_WINDOW_LABEL).is_some() {
        return Ok(());
    }

    let toolbar = WindowBuilder::new(
        app,
        TOOLBAR_WINDOW_LABEL,
        WindowUrl::App(TOOLBAR_WINDOW_PATH.into()),
    )
    .title("VoiceReader Toolbar")
    .inner_size(360.0, 108.0)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()
    .context("Failed to build toolbar window")?;

    #[cfg(target_os = "macos")]
    {
        use objc::{msg_send, sel, sel_impl, runtime::Object};
        let native = toolbar.ns_window()? as *mut Object;
        // Floating controls must accompany other apps across Spaces, full-screen
        // windows and Stage Manager. Values come from AppKit's NSWindow.h.
        unsafe {
            let behavior: usize = msg_send![native, collectionBehavior];
            let behavior = (behavior & !((1 << 7) | (1 << 9) | (1 << 16) | (1 << 17)))
                | (1 << 0) | (1 << 8) | (1 << 18);
            let _: () = msg_send![native, setCollectionBehavior: behavior];
            let _: () = msg_send![native, setHidesOnDeactivate: false];
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = toolbar;
    Ok(())
}

#[tauri::command]
fn hide_playback_toolbar(app: AppHandle) -> Result<(), String> {
    let toolbar = app.get_window(TOOLBAR_WINDOW_LABEL)
        .ok_or_else(|| "Playback toolbar was not created".to_string())?;
    toolbar.hide().map_err(|err| err.to_string())
}

#[tauri::command]
fn show_playback_toolbar(app: AppHandle) -> Result<(), String> {
    let toolbar = app.get_window(TOOLBAR_WINDOW_LABEL)
        .ok_or_else(|| "Playback toolbar was not created".to_string())?;
    #[cfg(target_os = "macos")]
    {
        // Tao's show() makes the window key and steals focus from the text
        // source. AppKit can display a floating window without activating it.
        let native = toolbar.ns_window().map_err(|err| err.to_string())? as usize;
        toolbar.run_on_main_thread(move || {
            use objc::{msg_send, sel, sel_impl, runtime::Object};
            unsafe { let _: () = msg_send![native as *mut Object, orderFrontRegardless]; }
        }).map_err(|err| err.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    toolbar.show().map_err(|err| err.to_string())
}

#[tauri::command]
async fn app_bootstrap(app: AppHandle, state: State<'_, SharedState>) -> Result<BootstrapPayload, String> {
    let mut startup_error: Option<String> = None;
    if let Err(err) = ensure_engine_ready(&app, &state.inner).await {
        let msg = to_cmd_error(err);
        startup_error = Some(msg.clone());
        if let Ok(mut guard) = state.inner.lock() {
            guard.startup_error = Some(msg);
        }
    }

    let health = match engine_health_inner(&state.inner).await {
        Ok(payload) => payload,
        Err(err) => {
            let msg = to_cmd_error(err);
            if startup_error.is_none() {
                startup_error = Some(msg.clone());
            }
            json!({
                "status": "unavailable",
                "error": startup_error.clone().unwrap_or(msg),
            })
        }
    };

    let voices = match engine_list_voices_inner(&state.inner).await {
        Ok(payload) => payload,
        Err(err) => {
            let msg = to_cmd_error(err);
            if startup_error.is_none() {
                startup_error = Some(msg.clone());
            }
            json!({
                "voices": [],
                "error": startup_error.clone().unwrap_or(msg),
            })
        }
    };

    let snapshot = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        (
            guard.hotkey.clone(),
            guard.selected_voice_id.clone(),
            guard.selected_model.clone(),
            active_speaker_for_model(&guard),
            guard.startup_error.clone(),
            audio8_downloaded(&guard),
        )
    };
    let selected_model = snapshot.2.clone();

    Ok(BootstrapPayload {
        hotkey: snapshot.0,
        selected_voice_id: snapshot.1,
        selected_model,
        selected_speaker: snapshot.3,
        startup_error: snapshot.4.or(startup_error),
        build_variant: BUILD_VARIANT.to_string(),
        qwen_enabled: qwen_modes_enabled(),
        audio8_supported: audio8_supported(),
        audio8_downloaded: snapshot.5,
        models: model_options(snapshot.5),
        preset_speakers: speaker_presets(&snapshot.2),
        health,
        voices,
    })
}

#[tauri::command]
async fn engine_health(app: AppHandle, state: State<'_, SharedState>) -> Result<Value, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
    engine_health_inner(&state.inner).await.map_err(to_cmd_error)
}

#[tauri::command]
async fn engine_list_voices(app: AppHandle, state: State<'_, SharedState>) -> Result<Value, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
    engine_list_voices_inner(&state.inner).await.map_err(to_cmd_error)
}

#[tauri::command]
fn engine_runtime_status(state: State<'_, SharedState>) -> Result<EngineRuntimePayload, String> {
    let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
    let (running, pid) = runtime_snapshot(&mut guard);
    let active_speaker = active_speaker_for_model(&guard);
    Ok(EngineRuntimePayload {
        running,
        pid,
        base_url: guard.base_url.clone(),
        selected_voice_id: guard.selected_voice_id.clone(),
        selected_model: guard.selected_model.clone(),
        selected_speaker: active_speaker,
        model_label: model_label(&guard.selected_model).to_string(),
        device_label: device_label(&guard),
    })
}

fn compute_device_payload(state: &EngineState) -> ComputeDevicePayload {
    #[cfg(feature = "build-base")]
    {
        return ComputeDevicePayload {
            preference: state.compute_device.clone(),
            gpu_supported: gpu_provider_available(),
            model_loaded: state.audio8_device.is_some(),
            active_device: state.audio8_device.as_ref().map(|(device, _)| device.clone()),
            note: state.audio8_device.as_ref().map(|(_, note)| note.clone()),
        };
    }

    #[cfg(not(feature = "build-base"))]
    {
        ComputeDevicePayload {
            preference: state.compute_device.clone(),
            gpu_supported: false,
            model_loaded: false,
            active_device: None,
            note: None,
        }
    }
}

#[tauri::command]
fn get_compute_device(state: State<'_, SharedState>) -> Result<ComputeDevicePayload, String> {
    let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
    Ok(compute_device_payload(&guard))
}

/// Saves the Compute Device setting and, if a model that uses it is loaded, reloads that
/// model so the change applies immediately.
#[tauri::command]
async fn set_compute_device(
    app: AppHandle,
    state: State<'_, SharedState>,
    preference: String,
) -> Result<ComputeDevicePayload, String> {
    let normalized = preference.trim().to_lowercase();
    if !COMPUTE_DEVICE_VALUES.contains(&normalized.as_str()) {
        return Err("preference must be one of: auto, gpu, cpu".to_string());
    }

    #[cfg(feature = "build-base")]
    {
        let reload = {
            let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
            let changed = guard.compute_device != normalized;
            guard.compute_device = normalized.clone();
            let loaded = guard.local_audio8.is_some();
            if changed && loaded {
                // The decoder session is tied to its device, so the runtime is rebuilt.
                // Anything being spoken is stopped first.
                if let Some(cancel_flag) = guard.active_cancel_flag.as_ref() {
                    cancel_flag.store(true, Ordering::SeqCst);
                }
                guard.local_audio8 = None;
                guard.audio8_device = None;
            }
            changed && loaded && guard.selected_model == MODEL_AUDIO8
        };
        if let Err(err) = persist_compute_device(&app, &normalized) {
            emit_error(&app, &format!("Compute device was changed but not saved: {err:#}"));
        }
        if reload {
            ensure_audio8_loaded(&state.inner).await.map_err(to_cmd_error)?;
        }
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        return Ok(compute_device_payload(&guard));
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Err("Compute device selection is available in the Base build only.".to_string())
    }
}

#[tauri::command]
async fn engine_storage_paths(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<EngineStoragePathsPayload, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;

    let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
    Ok(EngineStoragePathsPayload {
        data_dir: guard.data_dir.clone(),
        models_dir: guard.models_dir.clone(),
        hf_cache_dir: guard.hf_cache_dir.clone(),
    })
}

#[tauri::command]
async fn prefetch_models(
    app: AppHandle,
    state: State<'_, SharedState>,
    mode: String,
) -> Result<PrefetchModelsResult, String> {
    if !qwen_modes_enabled() {
        return Err("Qwen model downloads are available in Full build only.".to_string());
    }

    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
    let normalized_mode = mode.trim().to_lowercase();
    if !matches!(
        normalized_mode.as_str(),
        "qwen_custom" | "qwen_base" | "qwen_all" | "all"
    ) {
        return Err("mode must be one of: qwen_custom, qwen_base, qwen_all, all".to_string());
    }

    let (base_url, token) = engine_endpoint(&state.inner).map_err(to_cmd_error)?;

    let response_payload = request_json(
        Method::POST,
        &format!("{base_url}/v1/models/prefetch"),
        &token,
        Some(json!({ "mode": normalized_mode })),
    )
    .await
    .map_err(to_cmd_error)?;
    let response: PrefetchModelsHttpResponse =
        serde_json::from_value(response_payload).map_err(|err| to_cmd_error(err.into()))?;

    {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.data_dir = response.data_dir.clone();
        guard.models_dir = response.models_dir.clone();
        guard.hf_cache_dir = response.hf_cache_dir.clone();
    }

    Ok(PrefetchModelsResult {
        ok: true,
        message: format!("Prefetch complete ({})", response.mode),
        mode: response.mode,
        downloaded: response.downloaded,
        data_dir: response.data_dir,
        models_dir: response.models_dir,
        hf_cache_dir: response.hf_cache_dir,
    })
}

#[tauri::command]
async fn audio8_model_status(app: AppHandle, state: State<'_, SharedState>) -> Result<Audio8ModelStatus, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        return Ok(Audio8ModelStatus {
            supported: true,
            downloaded: audio8_downloaded(&guard),
            loaded: guard.local_audio8.is_some(),
            model_dir: audio8_model_dir(Path::new(&guard.models_dir))
                .to_string_lossy()
                .to_string(),
            repo: AUDIO8_REPO.to_string(),
            download_size_bytes: AUDIO8_DOWNLOAD_SIZE_BYTES,
        });
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Ok(Audio8ModelStatus {
            supported: false,
            downloaded: false,
            loaded: false,
            model_dir: String::new(),
            repo: String::new(),
            download_size_bytes: AUDIO8_DOWNLOAD_SIZE_BYTES,
        })
    }
}

#[tauri::command]
async fn download_audio8_model(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        let model_dir = {
            let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
            audio8_model_dir(Path::new(&guard.models_dir))
        };
        if AUDIO8_DOWNLOAD_ACTIVE.swap(true, Ordering::SeqCst) {
            return Err("An Audio8 model download is already running.".to_string());
        }
        let file_count = AUDIO8_MODEL_FILES.len();
        let progress_app = app.clone();
        let result = download_model_files(
            AUDIO8_REPO,
            &AUDIO8_MODEL_FILES,
            &model_dir,
            move |file, file_index, downloaded_bytes, total_bytes| {
                let _ = progress_app.emit_all(
                    "voicereader:model-download",
                    ModelDownloadPayload {
                        model: MODEL_AUDIO8.to_string(),
                        state: "progress".to_string(),
                        file: file.to_string(),
                        file_index,
                        file_count,
                        downloaded_bytes,
                        total_bytes,
                        message: String::new(),
                    },
                );
            },
        )
        .await
        .and_then(|total_bytes| {
            if is_audio8_model_dir(&model_dir) {
                Ok(total_bytes)
            } else {
                Err(anyhow!("Audio8 model files are incomplete after download"))
            }
        });
        AUDIO8_DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);

        return match result {
            Ok(total_bytes) => {
                let message = format!("Audio8 TTS model downloaded to {}", model_dir.display());
                let _ = app.emit_all(
                    "voicereader:model-download",
                    ModelDownloadPayload {
                        model: MODEL_AUDIO8.to_string(),
                        state: "done".to_string(),
                        file: String::new(),
                        file_index: file_count,
                        file_count,
                        downloaded_bytes: total_bytes,
                        total_bytes,
                        message: message.clone(),
                    },
                );
                Ok(GenericResult { ok: true, message })
            }
            Err(err) => {
                let message = to_cmd_error(err);
                let _ = app.emit_all(
                    "voicereader:model-download",
                    ModelDownloadPayload {
                        model: MODEL_AUDIO8.to_string(),
                        state: "error".to_string(),
                        file: String::new(),
                        file_index: 0,
                        file_count,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        message: message.clone(),
                    },
                );
                Err(message)
            }
        };
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Err("Audio8 TTS is available in the Base build only.".to_string())
    }
}

#[tauri::command]
async fn asr_model_status(app: AppHandle, state: State<'_, SharedState>) -> Result<AsrModelStatus, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        let models_dir = Path::new(&guard.models_dir);
        return Ok(AsrModelStatus {
            supported: true,
            downloaded: !guard.models_dir.is_empty() && asr_models_downloaded(models_dir),
            model_dir: asr_model_dir(models_dir).to_string_lossy().to_string(),
            repo: ASR_REPO.to_string(),
            diarizer_repo: DIARIZER_REPO.to_string(),
            download_size_bytes: ASR_DOWNLOAD_SIZE_BYTES,
            default_max_speakers: DEFAULT_MAX_SPEAKERS,
            max_speakers_limit: MAX_SPEAKERS_LIMIT,
        });
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Ok(AsrModelStatus {
            supported: false,
            downloaded: false,
            model_dir: String::new(),
            repo: String::new(),
            diarizer_repo: String::new(),
            download_size_bytes: ASR_DOWNLOAD_SIZE_BYTES,
            default_max_speakers: 0,
            max_speakers_limit: 0,
        })
    }
}

#[tauri::command]
async fn download_asr_model(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        let models_dir = {
            let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
            PathBuf::from(&guard.models_dir)
        };
        if ASR_DOWNLOAD_ACTIVE.swap(true, Ordering::SeqCst) {
            return Err("A transcription model download is already running.".to_string());
        }
        let file_count = ASR_MODEL_FILES.len() + DIARIZER_MODEL_FILES.len();
        let emit = {
            let app = app.clone();
            move |state: &str, file: &str, file_index: usize, downloaded_bytes: u64, message: &str| {
                let _ = app.emit_all(
                    "voicereader:model-download",
                    ModelDownloadPayload {
                        model: MODEL_ASR.to_string(),
                        state: state.to_string(),
                        file: file.to_string(),
                        file_index,
                        file_count,
                        downloaded_bytes,
                        // The two repos are downloaded one after the other, so the total
                        // is the known size of both rather than what one repo reports.
                        total_bytes: ASR_DOWNLOAD_SIZE_BYTES.max(downloaded_bytes),
                        message: message.to_string(),
                    },
                );
            }
        };

        let result = async {
            let speech_bytes = download_model_files(
                ASR_REPO,
                &ASR_MODEL_FILES,
                &asr_model_dir(&models_dir),
                |file, file_index, downloaded_bytes, _| emit("progress", file, file_index, downloaded_bytes, ""),
            )
            .await?;
            download_model_files(
                DIARIZER_REPO,
                &DIARIZER_MODEL_FILES,
                &diarizer_model_dir(&models_dir),
                |file, file_index, downloaded_bytes, _| {
                    emit(
                        "progress",
                        file,
                        ASR_MODEL_FILES.len() + file_index,
                        speech_bytes + downloaded_bytes,
                        "",
                    )
                },
            )
            .await?;
            if asr_models_downloaded(&models_dir) {
                Ok(())
            } else {
                Err(anyhow!("Transcription model files are incomplete after download"))
            }
        }
        .await;
        ASR_DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);

        return match result {
            Ok(()) => {
                let message = format!(
                    "Transcription model downloaded to {}",
                    asr_model_dir(&models_dir).display()
                );
                emit("done", "", file_count, ASR_DOWNLOAD_SIZE_BYTES, &message);
                Ok(GenericResult { ok: true, message })
            }
            Err(err) => {
                let message = to_cmd_error(err);
                emit("error", "", 0, 0, &message);
                Err(message)
            }
        };
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Err("Transcription is available in the Base build only.".to_string())
    }
}

/// Deletes the downloaded Audio8 model. Refused while it downloads, while Read aloud uses it
/// as the selected model, or while a read-aloud job still holds the loaded runtime.
#[tauri::command]
async fn delete_audio8_model(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        // Claiming the download flag keeps a download from starting while files are removed.
        if AUDIO8_DOWNLOAD_ACTIVE.swap(true, Ordering::SeqCst) {
            return Err("The Audio8 model is downloading. Wait for it to finish, then delete it.".to_string());
        }
        let result = (|| {
            if AUDIO8_LOADING.load(Ordering::SeqCst) > 0 {
                return Err("Audio8 is loading. Wait for it to finish, then delete it.".to_string());
            }
            let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
            if guard.selected_model == MODEL_AUDIO8 {
                return Err("Audio8 is the selected Read aloud model. Switch Read aloud to Kyutai Pocket TTS first.".to_string());
            }
            if let Some(runtime) = guard.local_audio8.as_ref() {
                // Another holder means a read-aloud job is still using it.
                if Arc::strong_count(runtime) > 1 {
                    return Err("Audio8 is still reading aloud. Stop it, then delete the model.".to_string());
                }
            }
            guard.local_audio8 = None;
            Ok(PathBuf::from(&guard.models_dir))
        })()
        .and_then(|models_dir| delete_repo_dir(&models_dir, AUDIO8_REPO));
        AUDIO8_DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);
        result?;
        return Ok(GenericResult { ok: true, message: "Audio8 TTS model deleted.".to_string() });
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Err("Audio8 TTS is available in the Base build only.".to_string())
    }
}

/// Deletes the downloaded transcription models (speech recogniser and diarizer). Refused
/// while they download or while any transcription, including a voice-clip one, is running.
#[tauri::command]
async fn delete_asr_model(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        let models_dir = {
            let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
            PathBuf::from(&guard.models_dir)
        };
        if ASR_DOWNLOAD_ACTIVE.swap(true, Ordering::SeqCst) {
            return Err("The transcription model is downloading. Wait for it to finish, then delete it.".to_string());
        }
        let result = tauri::async_runtime::spawn_blocking(move || {
            // Held for the whole delete, so no transcription can start meanwhile.
            let job = ASR_JOB.lock().map_err(|_| "Transcription state lock poisoned".to_string())?;
            match job.as_ref() {
                Some((id, _)) if id == ASSISTANT_MIC_JOB => {
                    return Err("The Assistant is listening with this model. Close its microphone, then delete the model.".to_string())
                }
                Some(_) => return Err("A transcription is running. Stop it, then delete the model.".to_string()),
                None => {}
            }
            delete_repo_dir(&models_dir, ASR_REPO)?;
            delete_repo_dir(&models_dir, DIARIZER_REPO)
        })
        .await
        .map_err(|err| format!("Deleting the transcription model failed: {err}"))
        .and_then(|result| result);
        ASR_DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);
        result?;
        return Ok(GenericResult { ok: true, message: "Transcription model deleted.".to_string() });
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state);
        Err("Transcription is available in the Base build only.".to_string())
    }
}

/// Sends the Assistant's microphone session events to the page.
#[cfg(feature = "build-base")]
struct TauriMicEvents {
    app: AppHandle,
}

#[cfg(feature = "build-base")]
impl crate::assistant_voice::VoiceEvents for TauriMicEvents {
    fn level(&self, rms: f32) {
        let _ = self.app.emit_all("assistant:mic-level", json!({ "rms": rms }));
    }

    fn partial(&self, turn_id: u64, text: &str) {
        let _ = self.app.emit_all("assistant:mic-partial", json!({ "turn_id": turn_id, "text": text }));
    }

    fn final_text(&self, turn_id: u64, text: &str) {
        let _ = self.app.emit_all("assistant:mic-final", json!({ "turn_id": turn_id, "text": text }));
    }

    fn auto_turn(&self, turn_id: u64, started: bool) {
        let state = if started { "started" } else { "ended" };
        let _ = self.app.emit_all("assistant:mic-turn", json!({ "turn_id": turn_id, "state": state }));
    }

    fn auto_failed(&self, message: &str) {
        // The capture stage dropped the detector; a later enable loads a new one.
        if let Ok(mut loaded) = ASSISTANT_MIC_AUTO_LOADED.lock() {
            *loaded = None;
        }
        // The microphone keeps working for push-to-talk; only automatic sending stopped.
        let _ = self.app.emit_all("assistant:mic-auto-failed", json!({ "message": message }));
    }

    fn error(&self, message: &str) {
        let _ = self.app.emit_all("assistant:mic-error", json!({ "message": message }));
        // The session is dead: release it and the ASR slot. Not on this thread, which may be
        // one of the session's own.
        let app = self.app.clone();
        std::thread::spawn(move || end_assistant_mic(&app, "error"));
    }
}

/// Closes the Assistant's microphone session if one is open, and frees the ASR slot.
/// `reason` is sent with `assistant:mic-closed` ("transcription", "error", "closed", "exit").
#[cfg(feature = "build-base")]
fn end_assistant_mic(app: &AppHandle, reason: &str) {
    // Also tells an open still in progress to close what it opens.
    ASSISTANT_MIC_GENERATION.fetch_add(1, Ordering::SeqCst);
    let session = ASSISTANT_MIC.lock().ok().and_then(|mut session| session.take());
    let Some(session) = session else { return };
    session.close();
    release_transcription_job(ASSISTANT_MIC_JOB);
    let _ = app.emit_all("assistant:mic-closed", json!({ "reason": reason }));
}

#[cfg(not(feature = "build-base"))]
fn end_assistant_mic(_app: &AppHandle, _reason: &str) {}

/// Opens the Assistant's microphone and loads the speech recogniser (plan §7). Holds the ASR
/// slot until it is closed; refused while a transcription runs. Opening it again is a no-op.
#[tauri::command]
async fn assistant_mic_open(app: AppHandle, state: State<'_, SharedState>, device: Option<String>) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
        let models_dir = {
            let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
            PathBuf::from(&guard.models_dir)
        };
        if !asr_models_downloaded(&models_dir) {
            return Err("Voice input needs the transcription model. Download it on the Models page.".to_string());
        }
        {
            let mut job = ASR_JOB.lock().map_err(|_| "Transcription state lock poisoned".to_string())?;
            match job.as_ref() {
                Some((id, _)) if id == ASSISTANT_MIC_JOB => {
                    return Ok(GenericResult { ok: true, message: "The microphone is already open.".to_string() })
                }
                Some(_) => return Err("Transcription in progress. Stop it on the Transcribe page, then try again.".to_string()),
                None => *job = Some((ASSISTANT_MIC_JOB.to_string(), Arc::new(AtomicBool::new(false)))),
            }
        }
        let generation = ASSISTANT_MIC_GENERATION.load(Ordering::SeqCst);
        let events: Arc<dyn crate::assistant_voice::VoiceEvents> = Arc::new(TauriMicEvents { app: app.clone() });
        let opened = tauri::async_runtime::spawn_blocking(move || {
            crate::assistant_voice::VoiceSession::open(&models_dir, device.as_deref(), events)
        })
        .await
        .map_err(|err| format!("Opening the microphone failed: {err}"))
        .and_then(|result| result.map_err(to_cmd_error));
        return match opened {
            Ok(session) => {
                let mut slot = ASSISTANT_MIC.lock().map_err(|_| "Microphone state lock poisoned".to_string())?;
                // Closed (or failed) while it was opening: don't publish it.
                if ASSISTANT_MIC_GENERATION.load(Ordering::SeqCst) != generation {
                    drop(slot);
                    session.close();
                    release_transcription_job(ASSISTANT_MIC_JOB);
                    return Err("The microphone was closed while it was opening.".to_string());
                }
                *slot = Some(session);
                Ok(GenericResult { ok: true, message: "Microphone open.".to_string() })
            }
            Err(message) => {
                release_transcription_job(ASSISTANT_MIC_JOB);
                Err(message)
            }
        };
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state, device);
        Err("Voice input is available in the Base build only.".to_string())
    }
}

#[cfg(feature = "build-base")]
fn with_assistant_mic(action: impl FnOnce(&crate::assistant_voice::VoiceSession) -> Result<()>) -> Result<(), String> {
    let session = ASSISTANT_MIC.lock().map_err(|_| "Microphone state lock poisoned".to_string())?;
    let session = session.as_ref().ok_or_else(|| "The microphone is not open.".to_string())?;
    action(session).map_err(to_cmd_error)
}

/// Starts a push-to-talk turn and returns its id (used with `assistant_mic_end` and in the
/// `assistant:mic-*` events).
#[tauri::command]
fn assistant_mic_begin() -> Result<u64, String> {
    #[cfg(feature = "build-base")]
    {
        let mut turn_id = 0;
        return with_assistant_mic(|session| {
            turn_id = session.next_turn_id();
            session.begin_turn(turn_id)
        })
        .map(|()| turn_id);
    }
    #[cfg(not(feature = "build-base"))]
    Err("Voice input is available in the Base build only.".to_string())
}

/// Ends the open turn; its text arrives as `assistant:mic-final`.
#[tauri::command]
fn assistant_mic_end(turn_id: u64) -> Result<(), String> {
    #[cfg(feature = "build-base")]
    return with_assistant_mic(|session| session.end_turn(turn_id));
    #[cfg(not(feature = "build-base"))]
    {
        let _ = turn_id;
        Err("Voice input is available in the Base build only.".to_string())
    }
}

/// Discards the open turn (no final text).
#[tauri::command]
fn assistant_mic_cancel(turn_id: u64) -> Result<(), String> {
    #[cfg(feature = "build-base")]
    return with_assistant_mic(|session| session.cancel_turn(turn_id));
    #[cfg(not(feature = "build-base"))]
    {
        let _ = turn_id;
        Err("Voice input is available in the Base build only.".to_string())
    }
}

/// Pre-roll while automatic turn-taking runs: it begins a turn only after hearing some speech.
#[cfg(feature = "build-base")]
const AUTO_PRE_ROLL: std::time::Duration = std::time::Duration::from_millis(800);

/// Turns automatic turn-taking (VAD + Smart Turn, plan §7.4) on or off for the open session.
/// While on, speech starts a turn and a completed pause ends it, reported as
/// `assistant:mic-turn` `{turn_id, state: "started" | "ended"}`; a detector failure switches it
/// off and is reported as `assistant:mic-auto-failed`. The detector runs inside the session's
/// capture thread, so its boundaries are exact. The page turns it off while an answer is
/// spoken and on again after playback drains. The first use downloads about 11 MB of models.
#[cfg(feature = "build-base")]
#[tauri::command]
async fn assistant_mic_set_auto(
    assistant: State<'_, crate::assistant_backend::AssistantState>,
    enabled: bool,
) -> Result<(), String> {
    let generation = ASSISTANT_MIC_AUTO_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let mic = ASSISTANT_MIC_GENERATION.load(Ordering::SeqCst);
    let loaded = ASSISTANT_MIC_AUTO_LOADED.lock().map(|loaded| *loaded == Some(mic)).unwrap_or(false);
    if !enabled {
        return if loaded { with_assistant_mic(|session| session.pause_auto(true)) } else { Ok(()) };
    }
    if loaded {
        return with_assistant_mic(|session| session.pause_auto(false));
    }
    with_assistant_mic(|_| Ok(()))?;
    let (smart_turn, vad) = assistant.turn_detection_models().await.map_err(to_cmd_error)?;
    let detector = tauri::async_runtime::spawn_blocking(move || {
        crate::assistant_turn::TurnDetector::new(&smart_turn, &vad, crate::assistant_turn::TurnDetectorConfig::default())
    })
    .await
    .map_err(|err| format!("Loading turn detection failed: {err}"))?
    .map_err(to_cmd_error)?;
    // A later call (for example a disable while the models loaded), or a new microphone
    // session, wins.
    if ASSISTANT_MIC_AUTO_GENERATION.load(Ordering::SeqCst) != generation || ASSISTANT_MIC_GENERATION.load(Ordering::SeqCst) != mic {
        return Ok(());
    }
    with_assistant_mic(|session| session.set_auto(Some(Box::new(detector)), AUTO_PRE_ROLL))?;
    if let Ok(mut loaded) = ASSISTANT_MIC_AUTO_LOADED.lock() {
        *loaded = Some(mic);
    }
    Ok(())
}

/// Closes the microphone and frees the speech recogniser.
#[tauri::command]
async fn assistant_mic_close(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || end_assistant_mic(&app, "closed"))
        .await
        .map_err(|err| format!("Closing the microphone failed: {err}"))
}

/// Removes `<models_dir>/<org>/<name>` for a Hugging Face `repo`, then the `<org>` folder if
/// it is left empty. Refuses symlinked folders so nothing outside `models_dir` is touched.
#[cfg(feature = "build-base")]
fn delete_repo_dir(models_dir: &Path, repo: &str) -> Result<(), String> {
    if models_dir.as_os_str().is_empty() {
        return Err("The models folder is not known yet.".to_string());
    }
    let mut parts = repo.split('/');
    let (Some(org), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(format!("Unexpected model repository name: {repo}"));
    };
    if [org, name].iter().any(|part| part.is_empty() || *part == "." || *part == "..") {
        return Err(format!("Unexpected model repository name: {repo}"));
    }
    let org_dir = models_dir.join(org);
    let repo_dir = org_dir.join(name);
    for path in [models_dir, org_dir.as_path(), repo_dir.as_path()] {
        if std::fs::symlink_metadata(path).map(|meta| meta.file_type().is_symlink()).unwrap_or(false) {
            return Err(format!("Refusing to delete through the symbolic link {}.", path.display()));
        }
    }
    if repo_dir.exists() {
        std::fs::remove_dir_all(&repo_dir).map_err(|err| format!("Failed to delete {}: {err}", repo_dir.display()))?;
    }
    // Only succeeds when empty; another model from the same publisher keeps it.
    let _ = std::fs::remove_dir(&org_dir);
    Ok(())
}


/// Clears the running transcription when its task ends, and tells the window if the
/// task ended without reporting a result (a panic inside the model code).
#[cfg(feature = "build-base")]
struct TranscriptionJobGuard {
    app: AppHandle,
    job_id: String,
    reported: bool,
}

#[cfg(feature = "build-base")]
impl TranscriptionJobGuard {
    fn emit(&self, kind: &str, turn: Option<&TranscriptTurn>, processed_secs: f32, total_secs: Option<f32>, message: &str) {
        self.emit_with_level(kind, turn, processed_secs, total_secs, 0.0, message);
    }

    fn emit_with_level(
        &self,
        kind: &str,
        turn: Option<&TranscriptTurn>,
        processed_secs: f32,
        total_secs: Option<f32>,
        level: f32,
        message: &str,
    ) {
        let _ = self.app.emit_all(
            "voicereader:transcript",
            TranscriptEventPayload {
                job_id: self.job_id.clone(),
                kind: kind.to_string(),
                turn: turn.map(|turn| TranscriptTurnPayload {
                    id: turn.id,
                    speaker: turn.speaker,
                    unknown: turn.speaker == UNKNOWN_SPEAKER,
                    start_secs: turn.start_secs,
                    end_secs: turn.end_secs,
                    text: turn.text.clone(),
                }),
                processed_secs,
                total_secs,
                level,
                message: message.to_string(),
            },
        );
    }

    /// Sends the final event. The job is released first, so the window can start the
    /// next transcription as soon as it hears about this one.
    fn finish(&mut self, kind: &str, processed_secs: f32, message: &str) {
        self.reported = true;
        release_transcription_job(&self.job_id);
        self.emit(kind, None, processed_secs, None, message);
    }
}

#[cfg(feature = "build-base")]
impl Drop for TranscriptionJobGuard {
    fn drop(&mut self) {
        if !self.reported {
            self.finish("error", 0.0, "Transcription stopped unexpectedly.");
        }
    }
}

/// Less speech than this from speakers beyond the limit is not worth a note.
#[cfg(feature = "build-base")]
const UNKNOWN_SPEAKER_NOTE_SECS: f32 = 2.0;

/// "42 s", "3 min 10 s" or "1 h 2 min".
#[cfg(feature = "build-base")]
fn format_duration(seconds: f32) -> String {
    let total = seconds.max(0.0).round() as u64;
    match (total / 3600, (total % 3600) / 60, total % 60) {
        (0, 0, secs) => format!("{secs} s"),
        (0, mins, secs) => format!("{mins} min {secs} s"),
        (hours, mins, _) => format!("{hours} h {mins} min"),
    }
}

#[cfg(feature = "build-base")]
fn release_transcription_job(job_id: &str) {
    if let Ok(mut job) = ASR_JOB.lock() {
        if job.as_ref().is_some_and(|(active, _)| active == job_id) {
            *job = None;
        }
    }
}

/// Starts a transcription on a background thread and returns its job id. `work` gets the
/// flag that `cancel_transcription` sets and a sink for the events to send to the window.
#[cfg(feature = "build-base")]
fn start_transcription_job<F>(app: &AppHandle, work: F) -> Result<TranscribeStartPayload, String>
where
    F: FnOnce(String, Arc<AtomicBool>, &mut dyn FnMut(TranscribeEvent<'_>)) -> Result<TranscribeSummary> + Send + 'static,
{
    // Starting a transcription ends the Assistant's microphone session (plan §7.1).
    end_assistant_mic(app, "transcription");
    let job_id = Uuid::new_v4().to_string();
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut job = ASR_JOB.lock().map_err(|_| "Transcription state lock poisoned".to_string())?;
        if job.is_some() {
            return Err("A transcription is already running.".to_string());
        }
        *job = Some((job_id.clone(), stop.clone()));
        crate::recording_export::clear_audio();
    }

    let mut job = TranscriptionJobGuard {
        app: app.clone(),
        job_id: job_id.clone(),
        reported: false,
    };
    tauri::async_runtime::spawn_blocking(move || {
        job.emit("loading", None, 0.0, None, "");
        let result = work(job.job_id.clone(), stop, &mut |event| match event {
            TranscribeEvent::Started { total_secs } => job.emit("started", None, 0.0, total_secs, ""),
            TranscribeEvent::Turn(turn) => job.emit("turn", Some(turn), 0.0, None, ""),
            TranscribeEvent::Progress {
                processed_secs,
                total_secs,
            } => job.emit("progress", None, processed_secs, total_secs, ""),
            TranscribeEvent::Level(level) => job.emit_with_level("level", None, 0.0, None, level, ""),
        });
        match result {
            Ok(summary) if summary.cancelled => job.finish("cancelled", summary.audio_secs, "Transcription stopped."),
            Ok(summary) => {
                let speakers: HashSet<usize> = summary
                    .turns
                    .iter()
                    .map(|turn| turn.speaker)
                    .filter(|&speaker| speaker != UNKNOWN_SPEAKER)
                    .collect();
                let speakers = format!(
                    "{} {}",
                    speakers.len(),
                    if speakers.len() == 1 { "speaker" } else { "speakers" }
                );
                let message = if summary.live {
                    format!("Recording finished. {}, {speakers}.", format_duration(summary.audio_secs))
                } else {
                    format!(
                        "Done. {} of audio, {speakers}, transcribed in {}.",
                        format_duration(summary.audio_secs),
                        format_duration(summary.elapsed_secs)
                    )
                };
                // People beyond the limit share the "Unknown speaker" label; say how to split them.
                let message = if summary.unknown_speaker_secs >= UNKNOWN_SPEAKER_NOTE_SECS {
                    format!(
                        "{message} About {} is from further speakers and is shown as Unknown speaker; raise Speakers to label them separately.",
                        format_duration(summary.unknown_speaker_secs)
                    )
                } else {
                    message
                };
                job.finish("done", summary.audio_secs, &message);
            }
            Err(err) => job.finish("error", 0.0, &to_cmd_error(err)),
        }
    });
    Ok(TranscribeStartPayload { job_id })
}

/// The models folder, once the engine is up and the transcription model is in it.
#[cfg(feature = "build-base")]
async fn transcription_models_dir(app: &AppHandle, state: &State<'_, SharedState>) -> Result<PathBuf, String> {
    ensure_engine_ready(app, &state.inner).await.map_err(to_cmd_error)?;
    let models_dir = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        PathBuf::from(&guard.models_dir)
    };
    if !asr_models_downloaded(&models_dir) {
        return Err("The transcription model is not downloaded yet. Download it on the Models page first.".to_string());
    }
    Ok(models_dir)
}

#[tauri::command]
async fn transcribe_audio_file(
    app: AppHandle,
    state: State<'_, SharedState>,
    path: String,
    max_speakers: Option<u32>,
) -> Result<TranscribeStartPayload, String> {
    #[cfg(feature = "build-base")]
    {
        let models_dir = transcription_models_dir(&app, &state).await?;
        let audio_path = PathBuf::from(path.trim());
        if !audio_path.is_file() {
            return Err(format!("File not found: {}", audio_path.display()));
        }
        let max_speakers = max_speakers.map(|value| value as usize).unwrap_or(DEFAULT_MAX_SPEAKERS);
        return start_transcription_job(&app, move |job_id, cancel, on_event| {
            let summary = transcribe_file(&models_dir, &audio_path, max_speakers, &cancel, on_event)?;
            crate::recording_export::keep_audio(job_id, crate::recording_export::SessionAudio { path: audio_path, _temporary_directory: None })?;
            Ok(summary)
        });
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state, path, max_speakers);
        Err("Transcription is available in the Base build only.".to_string())
    }
}

/// Transcribes the microphone until `cancel_transcription` is called. `device` is a name
/// from `list_audio_inputs`; without it the system default input is used.
#[tauri::command]
async fn transcribe_microphone_input(
    app: AppHandle,
    state: State<'_, SharedState>,
    device: Option<String>,
    max_speakers: Option<u32>,
) -> Result<TranscribeStartPayload, String> {
    #[cfg(feature = "build-base")]
    {
        let models_dir = transcription_models_dir(&app, &state).await?;
        let device = device.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        let max_speakers = max_speakers.map(|value| value as usize).unwrap_or(DEFAULT_MAX_SPEAKERS);
        return start_transcription_job(&app, move |job_id, stop, on_event| {
            let directory = tempfile::Builder::new().prefix("voicereader-recording-").tempdir()?;
            let path = directory.path().join("recording.wav");
            let summary = transcribe_microphone_recorded(&models_dir, device.as_deref(), max_speakers, stop, Some(&path), on_event)?;
            crate::recording_export::keep_audio(job_id, crate::recording_export::SessionAudio { path, _temporary_directory: Some(directory) })?;
            Ok(summary)
        });
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state, device, max_speakers);
        Err("Transcription is available in the Base build only.".to_string())
    }
}

/// Transcribes a voice-cloning reference clip (WAV, base64) and returns its text, so
/// the user does not have to type the transcript. Waits for the result.
#[tauri::command]
async fn transcribe_reference_clip(
    app: AppHandle,
    state: State<'_, SharedState>,
    wav_base64: String,
) -> Result<ClipTranscriptPayload, String> {
    #[cfg(feature = "build-base")]
    {
        let models_dir = transcription_models_dir(&app, &state).await?;
        let wav_bytes = BASE64_STANDARD
            .decode(wav_base64.trim())
            .map_err(|err| format!("The audio file could not be read: {err}"))?;
        // One model at a time: it takes about 1.3 GB while it is loaded.
        end_assistant_mic(&app, "transcription");
        let job_id = Uuid::new_v4().to_string();
        {
            let mut job = ASR_JOB.lock().map_err(|_| "Transcription state lock poisoned".to_string())?;
            if job.is_some() {
                return Err("A transcription is already running. Wait for it to finish, then try again.".to_string());
            }
            *job = Some((job_id.clone(), Arc::new(AtomicBool::new(false))));
        }
        let result = tauri::async_runtime::spawn_blocking(move || transcribe_clip(&models_dir, &wav_bytes)).await;
        release_transcription_job(&job_id);
        return match result {
            Ok(Ok(text)) => Ok(ClipTranscriptPayload { text }),
            Ok(Err(err)) => Err(to_cmd_error(err)),
            Err(err) => Err(format!("Transcription stopped unexpectedly: {err}")),
        };
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = (app, state, wav_base64);
        Err("Transcription is available in the Base build only.".to_string())
    }
}

#[tauri::command]
async fn list_audio_inputs() -> Result<Vec<AudioInputPayload>, String> {
    #[cfg(feature = "build-base")]
    {
        // Asking the system for its devices can take a moment, so keep it off the main thread.
        return tauri::async_runtime::spawn_blocking(|| {
            list_inputs()
                .into_iter()
                .map(|input| AudioInputPayload {
                    name: input.name,
                    is_default: input.is_default,
                })
                .collect()
        })
        .await
        .map_err(|err| format!("Failed to list microphones: {err}"));
    }

    #[cfg(not(feature = "build-base"))]
    Ok(Vec::new())
}

#[tauri::command]
fn cancel_transcription() -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        let job = ASR_JOB.lock().map_err(|_| "Transcription state lock poisoned".to_string())?;
        return Ok(match job.as_ref().filter(|(id, _)| id != ASSISTANT_MIC_JOB) {
            Some((_, cancel)) => {
                cancel.store(true, Ordering::SeqCst);
                GenericResult {
                    ok: true,
                    message: "Stopping transcription".to_string(),
                }
            }
            None => GenericResult {
                ok: false,
                message: "No transcription is running".to_string(),
            },
        });
    }

    #[cfg(not(feature = "build-base"))]
    Err("Transcription is available in the Base build only.".to_string())
}

/// Writes text to a path the user picked in a save dialog (transcript export).
#[tauri::command]
async fn save_text_file(path: String, contents: String) -> Result<GenericResult, String> {
    let path = PathBuf::from(path.trim());
    if path.as_os_str().is_empty() {
        return Err("No file name was given.".to_string());
    }
    std::fs::write(&path, contents).map_err(|err| format!("Failed to save {}: {err}", path.display()))?;
    Ok(GenericResult {
        ok: true,
        message: format!("Saved {}", path.display()),
    })
}

/// The job ID binds the export to the transcript shown in the UI.
#[tauri::command]
async fn export_recording_transcript(job_id: String, path: String, contents: String, format: String) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    {
        let destination = PathBuf::from(path.trim());
        if destination.as_os_str().is_empty() { return Err("No file name was given.".to_string()); }
        tauri::async_runtime::spawn_blocking(move || {
            crate::recording_export::export_session(&job_id, &destination, &contents, &format).map_err(to_cmd_error)?;
            Ok(GenericResult { ok: true, message: format!("Saved recording and transcription to {}", destination.display()) })
        }).await.map_err(|err| err.to_string())?
    }
    #[cfg(not(feature = "build-base"))]
    { let _ = (job_id, path, contents, format); Err("Recording export is available in the Base build only.".to_string()) }
}

/// Returns the Audio8 runtime, loading the model on first use.
#[cfg(feature = "build-base")]
async fn ensure_audio8_loaded(state: &Arc<Mutex<EngineState>>) -> Result<Arc<Mutex<LocalAudio8Runtime>>> {
    let (existing, data_dir, models_dir, compute) = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        (
            guard.local_audio8.clone(),
            guard.data_dir.clone(),
            guard.models_dir.clone(),
            ComputePreference::parse(&guard.compute_device).unwrap_or(ComputePreference::Auto),
        )
    };
    if let Some(runtime) = existing {
        return Ok(runtime);
    }

    struct LoadingGuard;
    impl Drop for LoadingGuard {
        fn drop(&mut self) {
            AUDIO8_LOADING.fetch_sub(1, Ordering::SeqCst);
        }
    }
    AUDIO8_LOADING.fetch_add(1, Ordering::SeqCst);
    let _loading = LoadingGuard;
    if AUDIO8_DOWNLOAD_ACTIVE.load(Ordering::SeqCst) {
        return Err(anyhow!("The Audio8 model is being downloaded or deleted. Try again when that finishes."));
    }
    let model_dir = audio8_model_dir(Path::new(&models_dir));
    if !is_audio8_model_dir(&model_dir) {
        return Err(anyhow!(
            "Audio8 TTS model is not downloaded yet. Use \"Download Audio8 model\" first."
        ));
    }
    let data_dir = PathBuf::from(data_dir);
    let runtime =
        tauri::async_runtime::spawn_blocking(move || LocalAudio8Runtime::new(&model_dir, &data_dir, compute))
            .await
            .map_err(|err| anyhow!("Audio8 model load task failed: {err}"))??;
    let device = (
        runtime.decoder_device_label().to_string(),
        runtime.decoder_note().to_string(),
    );
    let runtime = Arc::new(Mutex::new(runtime));

    let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
    if let Some(existing) = guard.local_audio8.clone() {
        return Ok(existing);
    }
    guard.local_audio8 = Some(runtime.clone());
    guard.audio8_device = Some(device);
    Ok(runtime)
}

#[tauri::command]
async fn restart_engine(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    #[cfg(feature = "build-base")]
    let model_before_restart = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.selected_model.clone()
    };

    shutdown_engine(&state.inner).await;
    initialize_engine_if_needed(&app, &state.inner)
        .await
        .map_err(to_cmd_error)?;

    // Starting the base runtime always selects Kyutai, because that is the only model
    // guaranteed to be present. A restart should come back on the model that was in use.
    #[cfg(feature = "build-base")]
    let mut message = "Engine restarted and ready".to_string();
    #[cfg(feature = "build-base")]
    if model_before_restart == MODEL_AUDIO8 {
        match ensure_audio8_loaded(&state.inner).await {
            Ok(_) => {
                let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_model = MODEL_AUDIO8.to_string();
            }
            Err(err) => {
                message = format!(
                    "Engine restarted on Kyutai Pocket TTS; Audio8 TTS could not be reloaded: {err:#}"
                );
            }
        }
    }

    let selected_model = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.selected_model.clone()
    };

    if selected_model == MODEL_CUSTOM {
        let _ = apply_custom_model_activation(&state.inner).await;
    } else if selected_model == MODEL_KYUTAI {
        let _ = apply_kyutai_model_activation(&state.inner).await;
    }

    #[cfg(feature = "build-full")]
    let message = "Engine sidecar restarted and handshake completed".to_string();

    Ok(GenericResult {
        ok: true,
        message,
    })
}

#[tauri::command]
async fn select_model(
    app: AppHandle,
    state: State<'_, SharedState>,
    model: String,
) -> Result<SelectModelResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
    let normalized = model.trim().to_string();
    if !qwen_modes_enabled() && normalized != MODEL_KYUTAI && normalized != MODEL_AUDIO8 {
        return Err("Qwen model modes are available in Full build only.".to_string());
    }

    match normalized.as_str() {
        MODEL_CUSTOM => {
            {
                let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_model = MODEL_CUSTOM.to_string();
            }
            let _ = apply_custom_model_activation(&state.inner)
                .await
                .map_err(to_cmd_error)?;
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            let selected_speaker = {
                let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_qwen_speaker.clone()
            };
            Ok(SelectModelResult {
                selected_model: MODEL_CUSTOM.to_string(),
                selected_speaker: selected_speaker.clone(),
                preset_speakers: speaker_presets(MODEL_CUSTOM),
                applied: true,
                message: "CustomVoice model is active for read-aloud".to_string(),
                health,
            })
        }
        MODEL_BASE => {
            {
                let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_model = MODEL_BASE.to_string();
            }
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            Ok(SelectModelResult {
                selected_model: MODEL_BASE.to_string(),
                selected_speaker: {
                    let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                    guard.selected_qwen_speaker.clone()
                },
                preset_speakers: speaker_presets(MODEL_CUSTOM),
                applied: false,
                message: "Base model mode is reserved for upcoming cloning UI".to_string(),
                health,
            })
        }
        MODEL_KYUTAI => {
            {
                let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_model = MODEL_KYUTAI.to_string();
            }
            let _ = apply_kyutai_model_activation(&state.inner)
                .await
                .map_err(to_cmd_error)?;
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            Ok(SelectModelResult {
                selected_model: MODEL_KYUTAI.to_string(),
                selected_speaker: {
                    let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                    guard.selected_kyutai_voice.clone()
                },
                preset_speakers: speaker_presets(MODEL_KYUTAI),
                applied: true,
                message: "Kyutai Pocket TTS model is active for read-aloud".to_string(),
                health,
            })
        }
        MODEL_AUDIO8 => {
            #[cfg(feature = "build-base")]
            {
                ensure_audio8_loaded(&state.inner).await.map_err(to_cmd_error)?;
                {
                    let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                    guard.selected_model = MODEL_AUDIO8.to_string();
                }
                let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
                return Ok(SelectModelResult {
                    selected_model: MODEL_AUDIO8.to_string(),
                    selected_speaker: AUDIO8_DEFAULT_SPEAKER.to_string(),
                    preset_speakers: speaker_presets(MODEL_AUDIO8),
                    applied: true,
                    message: "Audio8 TTS model is active for read-aloud".to_string(),
                    health,
                });
            }

            #[cfg(not(feature = "build-base"))]
            {
                Err("Audio8 TTS is available in the Base build only.".to_string())
            }
        }
        _ => Err("Unknown model id".to_string()),
    }
}

#[tauri::command]
fn set_selected_voice(state: State<'_, SharedState>, voice_id: String) -> Result<GenericResult, String> {
    let normalized = voice_id.trim().to_string();
    if normalized.is_empty() {
        return Err("voice_id cannot be empty".to_string());
    }

    let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
    guard.selected_voice_id = normalized.clone();
    Ok(GenericResult {
        ok: true,
        message: format!("Selected voice set to {normalized}"),
    })
}

#[tauri::command]
async fn clone_voice_from_audio(
    app: AppHandle,
    state: State<'_, SharedState>,
    display_name: String,
    wav_base64: String,
    language: Option<String>,
    ref_text: Option<String>,
) -> Result<CloneVoiceResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;

    let normalized_name = display_name.trim().to_string();
    if normalized_name.is_empty() {
        return Err("display_name cannot be empty".to_string());
    }
    if wav_base64.trim().is_empty() {
        return Err("wav_base64 cannot be empty".to_string());
    }

    let selected_model = {
        let guard = state
            .inner
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        guard.selected_model.clone()
    };
    if selected_model != MODEL_KYUTAI && selected_model != MODEL_AUDIO8 {
        return Err(
            "Voice cloning is available for Kyutai Pocket TTS and Audio8 TTS. Switch to one of those models first."
                .to_string(),
        );
    }

    #[cfg(feature = "build-base")]
    {
        let wav_bytes = BASE64_STANDARD
            .decode(wav_base64.trim())
            .map_err(|err| format!("Invalid wav_base64 payload: {err}"))?;
        let language_hint = normalize_optional_text(language);
        let ref_text = normalize_optional_text(ref_text);

        // Audio8 conditions on the transcript as well as the audio, so it is mandatory there.
        let audio8_runtime = if selected_model == MODEL_AUDIO8 {
            if ref_text.is_none() {
                return Err(
                    "Audio8 voice cloning needs the exact transcript of the reference audio.".to_string(),
                );
            }
            Some(ensure_audio8_loaded(&state.inner).await.map_err(to_cmd_error)?)
        } else {
            None
        };

        let runtime = local_kyutai_runtime(&state.inner).map_err(to_cmd_error)?;

        let cloned_meta = {
            let mut runtime_guard = runtime
                .lock()
                .map_err(|_| "Kyutai runtime lock poisoned".to_string())?;
            runtime_guard
                .clone_voice(&normalized_name, &wav_bytes, language_hint, ref_text)
                .map_err(to_cmd_error)?
        };

        if let Some(audio8) = audio8_runtime {
            let registered = audio8
                .lock()
                .map_err(|_| anyhow!("Audio8 runtime lock poisoned"))
                .and_then(|mut audio8_guard| {
                    audio8_guard.register_voice(
                        &cloned_meta.voice_id,
                        &wav_bytes,
                        cloned_meta.ref_text.as_deref().unwrap_or_default(),
                    )
                });
            if let Err(err) = registered {
                // Do not leave behind a voice that cannot be used with the active model.
                if let Ok(mut runtime_guard) = runtime.lock() {
                    let _ = runtime_guard.delete_voice(&cloned_meta.voice_id);
                }
                return Err(to_cmd_error(err));
            }
        }

        {
            let mut guard = state
                .inner
                .lock()
                .map_err(|_| "State lock poisoned".to_string())?;
            guard.selected_voice_id = cloned_meta.voice_id.clone();
        }

        return Ok(CloneVoiceResult {
            ok: true,
            message: format!(
                "Cloned voice saved: {} ({})",
                cloned_meta.display_name, cloned_meta.voice_id
            ),
            voice_id: cloned_meta.voice_id,
        });
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token) = engine_endpoint(&state.inner).map_err(to_cmd_error)?;

    let mut clone_payload = serde_json::Map::new();
    clone_payload.insert("display_name".to_string(), Value::String(normalized_name.clone()));
    clone_payload.insert(
        "ref_audio".to_string(),
        json!({
            "wav_base64": wav_base64,
        }),
    );
    if let Some(normalized_language) = normalize_optional_text(language) {
        clone_payload.insert("language".to_string(), Value::String(normalized_language));
    }
    if let Some(normalized_ref_text) = normalize_optional_text(ref_text) {
        clone_payload.insert("ref_text".to_string(), Value::String(normalized_ref_text));
    }

    let response_payload = request_json(
        Method::POST,
        &format!("{base_url}/v1/voices/clone"),
        &token,
        Some(Value::Object(clone_payload)),
    )
    .await
    .map_err(to_cmd_error)?;
    let clone_response: CloneVoiceHttpResponse =
        serde_json::from_value(response_payload).map_err(|err| to_cmd_error(err.into()))?;

    {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        guard.selected_voice_id = clone_response.voice_id.clone();
    }

    Ok(CloneVoiceResult {
        ok: true,
        message: format!(
            "Cloned voice saved: {} ({})",
            normalized_name, clone_response.voice_id
        ),
        voice_id: clone_response.voice_id,
    })
    }
}

#[tauri::command]
async fn update_saved_voice(
    app: AppHandle,
    state: State<'_, SharedState>,
    voice_id: String,
    display_name: String,
    language: Option<String>,
    description: Option<String>,
) -> Result<GenericResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;

    let normalized_voice_id = voice_id.trim().to_string();
    if normalized_voice_id.is_empty() {
        return Err("voice_id cannot be empty".to_string());
    }
    if normalized_voice_id == "0" {
        return Err("Built-in default voice cannot be edited".to_string());
    }

    let normalized_name = display_name.trim().to_string();
    if normalized_name.is_empty() {
        return Err("display_name cannot be empty".to_string());
    }

    #[cfg(feature = "build-base")]
    {
        let runtime = local_kyutai_runtime(&state.inner).map_err(to_cmd_error)?;

        let updated = {
            let mut runtime_guard = runtime
                .lock()
                .map_err(|_| "Kyutai runtime lock poisoned".to_string())?;
            runtime_guard
                .update_voice(
                    &normalized_voice_id,
                    &normalized_name,
                    normalize_optional_text(language),
                    normalize_optional_text(description),
                )
                .map_err(to_cmd_error)?
        };

        return Ok(GenericResult {
            ok: true,
            message: format!(
                "Saved voice updated: {} ({})",
                updated.display_name, updated.voice_id
            ),
        });
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token) = engine_endpoint(&state.inner).map_err(to_cmd_error)?;

    let normalized_language = normalize_optional_text(language);
    let normalized_description = normalize_optional_text(description);
    let update_payload = json!({
        "display_name": normalized_name,
        "language": normalized_language,
        "description": normalized_description,
    });

    let response_payload = request_json(
        Method::PATCH,
        &format!("{base_url}/v1/voices/{normalized_voice_id}"),
        &token,
        Some(update_payload),
    )
    .await
    .map_err(to_cmd_error)?;
    let response: VoiceSummaryHttpResponse =
        serde_json::from_value(response_payload).map_err(|err| to_cmd_error(err.into()))?;

    Ok(GenericResult {
        ok: true,
        message: format!("Saved voice updated: {} ({})", response.display_name, response.voice_id),
    })
    }
}

#[tauri::command]
async fn delete_saved_voice(
    app: AppHandle,
    state: State<'_, SharedState>,
    voice_id: String,
) -> Result<GenericResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;

    let normalized_voice_id = voice_id.trim().to_string();
    if normalized_voice_id.is_empty() {
        return Err("voice_id cannot be empty".to_string());
    }
    if normalized_voice_id == "0" {
        return Err("Built-in default voice cannot be deleted".to_string());
    }

    #[cfg(feature = "build-base")]
    {
        let runtime = local_kyutai_runtime(&state.inner).map_err(to_cmd_error)?;
        {
            let mut runtime_guard = runtime
                .lock()
                .map_err(|_| "Kyutai runtime lock poisoned".to_string())?;
            runtime_guard
                .delete_voice(&normalized_voice_id)
                .map_err(to_cmd_error)?;
        }
        let audio8_runtime = {
            let guard = state
                .inner
                .lock()
                .map_err(|_| "State lock poisoned".to_string())?;
            guard.local_audio8.clone()
        };
        if let Some(audio8) = audio8_runtime {
            if let Ok(mut audio8_guard) = audio8.lock() {
                audio8_guard.invalidate_voice(&normalized_voice_id);
            }
        }

        {
            let mut guard = state
                .inner
                .lock()
                .map_err(|_| "State lock poisoned".to_string())?;
            if guard.selected_voice_id == normalized_voice_id {
                guard.selected_voice_id = "0".to_string();
            }
        }

        return Ok(GenericResult {
            ok: true,
            message: format!("Deleted saved voice {normalized_voice_id}"),
        });
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token) = engine_endpoint(&state.inner).map_err(to_cmd_error)?;

    let _ = request_json(
        Method::DELETE,
        &format!("{base_url}/v1/voices/{normalized_voice_id}"),
        &token,
        None,
    )
    .await
    .map_err(to_cmd_error)?;

    {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        if guard.selected_voice_id == normalized_voice_id {
            guard.selected_voice_id = "0".to_string();
        }
    }

    Ok(GenericResult {
        ok: true,
        message: format!("Deleted saved voice {normalized_voice_id}"),
    })
    }
}

#[tauri::command]
async fn set_preset_speaker(
    app: AppHandle,
    state: State<'_, SharedState>,
    speaker_id: String,
) -> Result<SelectModelResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;

    let selected_model = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.selected_model.clone()
    };

    match selected_model.as_str() {
        MODEL_CUSTOM => {
            if !qwen_modes_enabled() {
                return Err("Qwen preset speakers are available in Full build only.".to_string());
            }
            if !QWEN_SPEAKER_PRESETS.iter().any(|row| row.id == speaker_id) {
                return Err("Unsupported Qwen speaker id".to_string());
            }

            {
                let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_qwen_speaker = speaker_id.clone();
            }

            let _ = apply_custom_model_activation(&state.inner)
                .await
                .map_err(to_cmd_error)?;
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            Ok(SelectModelResult {
                selected_model: MODEL_CUSTOM.to_string(),
                selected_speaker: speaker_id.clone(),
                preset_speakers: speaker_presets(MODEL_CUSTOM),
                applied: true,
                message: format!("Qwen preset speaker switched to {speaker_id}"),
                health,
            })
        }
        MODEL_KYUTAI => {
            if !KYUTAI_VOICE_PRESETS.iter().any(|row| row.id == speaker_id) {
                return Err("Unsupported Kyutai voice prompt".to_string());
            }

            {
                let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
                guard.selected_kyutai_voice = speaker_id.clone();
            }

            let _ = apply_kyutai_model_activation(&state.inner)
                .await
                .map_err(to_cmd_error)?;
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            Ok(SelectModelResult {
                selected_model: MODEL_KYUTAI.to_string(),
                selected_speaker: speaker_id.clone(),
                preset_speakers: speaker_presets(MODEL_KYUTAI),
                applied: true,
                message: format!("Kyutai voice prompt switched to {speaker_id}"),
                health,
            })
        }
        MODEL_AUDIO8 => {
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            Ok(SelectModelResult {
                selected_model: MODEL_AUDIO8.to_string(),
                selected_speaker: AUDIO8_DEFAULT_SPEAKER.to_string(),
                preset_speakers: speaker_presets(MODEL_AUDIO8),
                applied: true,
                message: "Audio8 uses its built-in voice or a saved cloned voice".to_string(),
                health,
            })
        }
        _ => {
            let health = engine_health_inner(&state.inner).await.map_err(to_cmd_error)?;
            Ok(SelectModelResult {
                selected_model,
                selected_speaker: speaker_id,
                preset_speakers: speaker_presets(MODEL_CUSTOM),
                applied: false,
                message: "Preset is ignored in base clone mode".to_string(),
                health,
            })
        }
    }
}

#[tauri::command]
fn set_speak_settings(
    app: AppHandle,
    state: State<'_, SharedState>,
    rate: f32,
    volume: f32,
    chunk_max_chars: u32,
) -> Result<GenericResult, String> {
    if !(0.25..=4.0).contains(&rate) {
        return Err("rate must be in [0.25, 4.0]".to_string());
    }
    if !(0.0..=2.0).contains(&volume) {
        return Err("volume must be in [0.0, 2.0]".to_string());
    }
    if !(100..=2000).contains(&chunk_max_chars) {
        return Err("chunk_max_chars must be in [100, 2000]".to_string());
    }

    {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.speak_settings = SpeakSettingsState {
            rate,
            volume,
            chunk_max_chars,
        };
        #[cfg(feature = "build-base")]
        if let Some(active_steps) = guard.active_rate_steps.as_ref() {
            active_steps.store(rate_to_steps(rate), Ordering::SeqCst);
        }
    }

    let _ = app.emit_all("voicereader:rate-updated", RateUpdatedPayload { rate });

    #[cfg(feature = "build-full")]
    {
        let state_clone = state.inner.clone();
        let requested_rate = rate;
        tauri::async_runtime::spawn(async move {
            if let Err(err) = update_active_job_playback_rate_full(&state_clone, requested_rate).await {
                eprintln!("Active job rate update failed: {err:#}");
            }
        });
    }

    Ok(GenericResult {
        ok: true,
        message: "Playback settings updated".to_string(),
    })
}

#[tauri::command]
fn cycle_speak_rate(app: AppHandle, state: State<'_, SharedState>) -> Result<SpeakRateResult, String> {
    let next_rate = {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        let current_steps = (clamp_speak_rate(guard.speak_settings.rate) * 4.0).round() as i32;
        let clamped_steps = current_steps.clamp(1, 16);
        let next_steps = if clamped_steps >= 16 { 1 } else { clamped_steps + 1 };
        let next_rate = next_steps as f32 / 4.0;
        guard.speak_settings.rate = next_rate;
        #[cfg(feature = "build-base")]
        if let Some(active_steps) = guard.active_rate_steps.as_ref() {
            active_steps.store(next_steps as u32, Ordering::SeqCst);
        }
        next_rate
    };

    let _ = app.emit_all(
        "voicereader:rate-updated",
        RateUpdatedPayload { rate: next_rate },
    );

    #[cfg(feature = "build-full")]
    {
        let state_clone = state.inner.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = update_active_job_playback_rate_full(&state_clone, next_rate).await {
                eprintln!("Active job rate update failed: {err:#}");
            }
        });
    }

    Ok(SpeakRateResult {
        ok: true,
        message: format!("Playback rate set to {:.2}x", next_rate),
        rate: next_rate,
    })
}

#[tauri::command]
fn set_hotkey(
    app: AppHandle,
    state: State<'_, SharedState>,
    hotkey: String,
) -> Result<HotkeyResult, String> {
    let normalized = normalize_hotkey(&hotkey).map_err(to_cmd_error)?;
    if is_hotkey_os_reserved(&normalized) {
        return Err(
            "Alt+Space (Windows) and Cmd+Space (macOS) are OS-reserved. Use another hotkey."
                .to_string(),
        );
    }

    let previous = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.hotkey.clone()
    };

    if normalized == previous {
        return Ok(HotkeyResult {
            ok: true,
            message: "Hotkey unchanged".to_string(),
            hotkey: normalized,
        });
    }

    let mut manager = app.global_shortcut_manager();
    let _ = manager.unregister(&previous);

    if let Err(err) = register_hotkey_binding(&app, state.inner.clone(), &normalized) {
        let _ = register_hotkey_binding(&app, state.inner.clone(), &previous);
        return Err(to_cmd_error(err.context("Failed to register selected hotkey")));
    }

    {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.hotkey = normalized.clone();
    }

    if let Err(err) = persist_hotkey(&app, &normalized) {
        emit_error(&app, &format!("Hotkey set but could not persist settings: {err:#}"));
    }

    let _ = app.emit_all(
        "voicereader:hotkey-updated",
        HotkeyUpdatedPayload {
            hotkey: normalized.clone(),
        },
    );

    Ok(HotkeyResult {
        ok: true,
        message: format!("Global hotkey updated to {normalized}"),
        hotkey: normalized,
    })
}

#[tauri::command]
async fn speak_text(
    app: AppHandle,
    state: State<'_, SharedState>,
    text: String,
) -> Result<GenericResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
    let job_id = speak_and_stream(&app, &state.inner, text, "manual", "")
        .await
        .map_err(to_cmd_error)?;
    Ok(GenericResult {
        ok: true,
        message: format!("Speak job started: {job_id}"),
    })
}

#[tauri::command]
async fn trigger_read_selection(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;
    read_selection_and_speak_inner(&app, &state.inner)
        .await
        .map_err(to_cmd_error)?;
    Ok(GenericResult {
        ok: true,
        message: "Read-selection hotkey flow triggered".to_string(),
    })
}

#[tauri::command]
async fn cancel_active_job(app: AppHandle, state: State<'_, SharedState>) -> Result<GenericResult, String> {
    ensure_engine_ready(&app, &state.inner).await.map_err(to_cmd_error)?;

    let job_id = {
        let guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.last_job_id.clone()
    };

    let Some(job_id) = job_id else {
        return Ok(GenericResult {
            ok: true,
            message: "No active job to cancel".to_string(),
        });
    };

    {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.suppressed_job_ids.insert(job_id.clone());
    }
    let _ = app.emit_all(
        "voicereader:job-cancel-requested",
        JobCancelRequestedPayload {
            job_id: job_id.clone(),
        },
    );

    #[cfg(feature = "build-base")]
    {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        if let Some(cancel_flag) = guard.active_cancel_flag.as_ref() {
            cancel_flag.store(true, Ordering::SeqCst);
        }
        guard.active_rate_steps = None;
        if guard.last_job_id.as_deref() == Some(job_id.as_str()) {
            guard.last_job_id = None;
        }
        return Ok(GenericResult {
            ok: true,
            message: format!("Cancel request sent for job {job_id}"),
        });
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token) = engine_endpoint(&state.inner).map_err(to_cmd_error)?;

    let _ = request_json(
        Method::POST,
        &format!("{base_url}/v1/cancel"),
        &token,
        Some(json!({ "job_id": job_id })),
    )
    .await
    .map_err(to_cmd_error)?;

    {
        let mut guard = state.inner.lock().map_err(|_| "State lock poisoned".to_string())?;
        if guard.last_job_id.as_deref() == Some(job_id.as_str()) {
            guard.last_job_id = None;
        }
    }

    Ok(GenericResult {
        ok: true,
        message: format!("Cancel request sent for job {job_id}"),
    })
    }
}

fn register_hotkey(app: &AppHandle, state: Arc<Mutex<EngineState>>) -> Result<()> {
    let hotkey = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        guard.hotkey.clone()
    };

    if is_hotkey_os_reserved(&hotkey) {
        return Err(anyhow!(
            "Selected hotkey {hotkey} is OS-reserved. Use a non-reserved combination."
        ));
    }

    if register_hotkey_binding(app, state.clone(), &hotkey).is_ok() {
        return Ok(());
    }

    if hotkey != DEFAULT_FALLBACK_HOTKEY {
        register_hotkey_binding(app, state.clone(), DEFAULT_FALLBACK_HOTKEY)
            .with_context(|| format!("Failed to register fallback hotkey {DEFAULT_FALLBACK_HOTKEY}"))?;
        if let Ok(mut guard) = state.lock() {
            guard.hotkey = DEFAULT_FALLBACK_HOTKEY.to_string();
        }
        let _ = persist_hotkey(app, DEFAULT_FALLBACK_HOTKEY);
        let _ = app.emit_all(
            "voicereader:hotkey-updated",
            HotkeyUpdatedPayload {
                hotkey: DEFAULT_FALLBACK_HOTKEY.to_string(),
            },
        );
        return Ok(());
    }

    Err(anyhow!("Failed to register global hotkey {hotkey}"))
}

fn register_hotkey_binding(app: &AppHandle, state: Arc<Mutex<EngineState>>, hotkey: &str) -> Result<()> {
    let hotkey = normalize_hotkey(hotkey)?;
    let app_handle = app.clone();
    app.global_shortcut_manager()
        .register(&hotkey, move || {
            let app_clone = app_handle.clone();
            if should_ignore_hotkey_while_app_focused(&app_clone) {
                return;
            }
            let state_clone = state.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = read_selection_and_speak_inner(&app_clone, &state_clone).await {
                    emit_error(&app_clone, &format!("Hotkey flow failed: {err:#}"));
                }
            });
        })
        .with_context(|| format!("Failed to register global hotkey {hotkey}"))?;

    Ok(())
}

#[tauri::command]
fn selection_access(prompt: bool) -> serde_json::Value {
    json!({ "required": cfg!(target_os = "macos"), "allowed": crate::selection::selection_access_allowed(prompt) })
}

fn should_ignore_hotkey_while_app_focused(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        // Query the actual foreground process. Window focus can be cached when
        // a global Carbon hotkey arrives after switching to another application.
        let _ = app;
        return crate::selection::own_app_is_frontmost();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Some(window) = app.get_window("main") else { return false; };
        window.is_focused().unwrap_or(false)
    }
}

async fn read_selection_and_speak_inner(app: &AppHandle, state: &Arc<Mutex<EngineState>>) -> Result<()> {
    ensure_engine_ready(app, state).await?;

    // Capture source window before simulated Ctrl+C changes focus state.
    let source_window = get_foreground_window_title().unwrap_or_default();
    let text = capture_selected_text_from_active_app(app).await?;
    let Some(text) = text else {
        let _ = app.emit_all(
            "voicereader:selection-empty",
            json!({ "reason": "no_selection_detected" }),
        );
        return Ok(());
    };

    let _ = speak_and_stream(
        app,
        state,
        text,
        "hotkey_selection_capture",
        &source_window,
    )
    .await?;
    Ok(())
}

async fn speak_and_stream(
    app: &AppHandle,
    state: &Arc<Mutex<EngineState>>,
    text: String,
    source: &str,
    source_window: &str,
) -> Result<String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err(anyhow!("Speak text cannot be empty"));
    }

    let (voice_id, selected_model, settings) = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        (guard.selected_voice_id.clone(), guard.selected_model.clone(), guard.speak_settings.clone())
    };

    if selected_model != MODEL_CUSTOM && selected_model != MODEL_KYUTAI && selected_model != MODEL_AUDIO8 {
        return Err(anyhow!(
            "Current model mode ({selected_model}) is not enabled for read-aloud yet. Switch to qwen_custom_voice or kyutai_pocket_tts."
        ));
    }

    #[cfg(feature = "build-base")]
    {
        if selected_model != MODEL_KYUTAI && selected_model != MODEL_AUDIO8 {
            return Err(anyhow!(
                "Base build supports Kyutai Pocket TTS and Audio8 TTS only. Switch model to one of those."
            ));
        }

        let audio8_runtime = if selected_model == MODEL_AUDIO8 {
            Some(ensure_audio8_loaded(state).await?)
        } else {
            None
        };
        let local_runtime = local_kyutai_runtime(state)?;
        let selected_preset = {
            let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            guard.selected_kyutai_voice.clone()
        };

        let previous_cancel = {
            let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            guard.active_cancel_flag.clone()
        };
        if let Some(flag) = previous_cancel {
            flag.store(true, Ordering::SeqCst);
        }

        let job_id = Uuid::new_v4().to_string();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let active_rate_steps = Arc::new(AtomicU32::new(rate_to_steps(settings.rate)));
        {
            let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            guard.last_job_id = Some(job_id.clone());
            guard.active_cancel_flag = Some(cancel_flag.clone());
            guard.active_rate_steps = Some(active_rate_steps.clone());
            guard.suppressed_job_ids.remove(&job_id);
            if guard.suppressed_job_ids.len() > 128 {
                guard.suppressed_job_ids.clear();
            }
        }

        let _ = app.emit_all(
            "voicereader:job-started",
            JobStartedPayload {
                job_id: job_id.clone(),
                ws_url: format!("local://stream/{job_id}"),
                source: source.to_string(),
                source_window: source_window.to_string(),
                rate: settings.rate,
                rate_applied_by_player: crate::audio_pipeline::player_applies_rate(),
                kind: None,
            },
        );

        let app_clone = app.clone();
        let state_clone = state.clone();
        let job_id_clone = job_id.clone();
        tauri::async_runtime::spawn(async move {
            let stream_result: Result<()> = (|| {
                // had_audio is returned from stream_synthesize rather than captured via
                // &mut in the closure, so the closure is Fn + Send + 'static. The 'static
                // bound requires the closure to own its captures, so we move dedicated
                // clones in rather than borrowing the outer locals.
                let app_for_chunk = app_clone.clone();
                let job_id_for_chunk = job_id_clone.clone();
                let on_chunk = move |chunk_index: usize, pcm: &[i16], sample_rate: u32| -> Result<()> {
                    let mut bytes = Vec::with_capacity(pcm.len() * 2);
                    for sample in pcm {
                        bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                    let payload = json!({
                        "type": "AUDIO_CHUNK",
                        "job_id": job_id_for_chunk.clone(),
                        "chunk_index": chunk_index,
                        "audio": {
                            "format": "pcm_s16le",
                            "sample_rate": sample_rate,
                            "channels": 1,
                            "data_base64": BASE64_STANDARD.encode(&bytes),
                        }
                    });
                    let _ = app_for_chunk.emit_all("voicereader:ws-event", payload);
                    Ok(())
                };
                let emit_job_started = || {
                    let _ = app_clone.emit_all(
                        "voicereader:ws-event",
                        json!({
                            "type": "JOB_STARTED",
                            "job_id": job_id_clone.clone(),
                        }),
                    );
                };

                let (stream_end, had_audio) = match audio8_runtime {
                    Some(audio8) => {
                        let mut runtime = audio8
                            .lock()
                            .map_err(|_| anyhow!("Audio8 runtime lock poisoned"))?;
                        emit_job_started();
                        runtime.stream_synthesize(
                            &voice_id,
                            &trimmed,
                            settings.chunk_max_chars,
                            settings.volume,
                            &cancel_flag,
                            &active_rate_steps,
                            on_chunk,
                        )?
                    }
                    None => {
                        let mut runtime = local_runtime
                            .lock()
                            .map_err(|_| anyhow!("Kyutai runtime lock poisoned"))?;
                        emit_job_started();
                        runtime.stream_synthesize(
                            &voice_id,
                            &selected_preset,
                            &trimmed,
                            settings.chunk_max_chars,
                            settings.volume,
                            &cancel_flag,
                            &active_rate_steps,
                            on_chunk,
                        )?
                    }
                };

                let terminal = match stream_end {
                    LocalJobEndState::Done => "JOB_DONE",
                    LocalJobEndState::Canceled => "JOB_CANCELED",
                };

                let _ = app_clone.emit_all(
                    "voicereader:ws-event",
                    json!({
                        "type": terminal,
                        "job_id": job_id_clone.clone(),
                        "had_audio": had_audio,
                    }),
                );
                Ok(())
            })();

            if let Err(err) = stream_result {
                let _ = app_clone.emit_all(
                    "voicereader:ws-event",
                    json!({
                        "type": "JOB_ERROR",
                        "job_id": job_id_clone.clone(),
                        "error": err.to_string(),
                    }),
                );
                emit_error(&app_clone, &format!("Local speech stream failed: {err:#}"));
            }

            if let Ok(mut guard) = state_clone.lock() {
                if guard.last_job_id.as_deref() == Some(job_id_clone.as_str()) {
                    guard.last_job_id = None;
                }
                // A newer job may have replaced this one and registered its own flags;
                // clearing those would leave it impossible to stop or to change its rate.
                if guard
                    .active_cancel_flag
                    .as_ref()
                    .is_some_and(|flag| Arc::ptr_eq(flag, &cancel_flag))
                {
                    guard.active_cancel_flag = None;
                    guard.active_rate_steps = None;
                }
                guard.suppressed_job_ids.remove(&job_id_clone);
            }
        });

        return Ok(job_id);
    }

    #[cfg(feature = "build-full")]
    let (base_url, token) = engine_endpoint(state)?;

    #[cfg(feature = "build-full")]
    {
    let speak_body = json!({
        "voice_id": voice_id,
        "text": trimmed,
        "settings": {
            "rate": settings.rate,
            "volume": settings.volume,
            "chunking": {
                "max_chars": settings.chunk_max_chars,
            }
        }
    });

    let speak_payload = request_json(
        Method::POST,
        &format!("{base_url}/v1/speak"),
        &token,
        Some(speak_body),
    )
    .await?;

    let speak_response: SpeakHttpResponse = serde_json::from_value(speak_payload)
        .context("Invalid /v1/speak response shape")?;

    {
        let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        guard.last_job_id = Some(speak_response.job_id.clone());
        guard.suppressed_job_ids.remove(&speak_response.job_id);
        if guard.suppressed_job_ids.len() > 128 {
            guard.suppressed_job_ids.clear();
        }
    }

    let _ = app.emit_all(
        "voicereader:job-started",
        JobStartedPayload {
            job_id: speak_response.job_id.clone(),
            ws_url: speak_response.ws_url.clone(),
            source: source.to_string(),
            source_window: source_window.to_string(),
            rate: settings.rate,
            // The sidecar stretches the audio itself.
            rate_applied_by_player: false,
            kind: None,
        },
    );

    let app_clone = app.clone();
    let state_clone = state.clone();
    let token_clone = token.clone();
    let ws_url = speak_response.ws_url.clone();
    let job_id = speak_response.job_id.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(err) = relay_ws_events(&app_clone, &state_clone, &ws_url, &token_clone, &job_id).await {
            emit_error(&app_clone, &format!("WS relay failed: {err:#}"));
        }
    });

    Ok(speak_response.job_id)
    }
}

#[cfg(feature = "build-full")]
async fn relay_ws_events(
    app: &AppHandle,
    state: &Arc<Mutex<EngineState>>,
    ws_url: &str,
    token: &str,
    job_id: &str,
) -> Result<()> {
    let protocol_header = format!("auth.bearer.v1, {token}");
    let mut request = ws_url
        .into_client_request()
        .context("Failed to construct WS request")?;
    request
        .headers_mut()
        .insert(SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_str(&protocol_header)?);

    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .context("Failed to connect WS stream")?;

    while let Some(message) = socket.next().await {
        if is_job_suppressed(state, job_id) {
            break;
        }
        match message {
            Ok(Message::Text(text)) => {
                let parsed: Value = serde_json::from_str(&text)
                    .unwrap_or_else(|_| json!({ "type": "RAW_TEXT", "raw": text.as_str() }));

                if is_job_suppressed(state, job_id) {
                    break;
                }

                let _ = app.emit_all("voicereader:ws-event", parsed.clone());

                if let Some(kind) = parsed.get("type").and_then(Value::as_str) {
                    if TERMINAL_EVENTS.contains(&kind) {
                        break;
                    }
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(anyhow!("WS stream read error: {err}"));
            }
        }
    }

    let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
    if guard.last_job_id.as_deref() == Some(job_id) {
        guard.last_job_id = None;
    }
    guard.suppressed_job_ids.remove(job_id);
    Ok(())
}

#[cfg(feature = "build-full")]
fn is_job_suppressed(state: &Arc<Mutex<EngineState>>, job_id: &str) -> bool {
    match state.lock() {
        Ok(guard) => guard.suppressed_job_ids.contains(job_id),
        Err(_) => false,
    }
}

async fn ensure_engine_ready(app: &AppHandle, state: &Arc<Mutex<EngineState>>) -> Result<()> {
    let running = {
        let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        runtime_snapshot(&mut guard).0
    };

    if running {
        return Ok(());
    }

    initialize_engine_if_needed(app, state).await
}

async fn initialize_engine_if_needed(app: &AppHandle, state: &Arc<Mutex<EngineState>>) -> Result<()> {
    let running = {
        let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        runtime_snapshot(&mut guard).0
    };
    if running {
        return Ok(());
    }

    #[cfg(feature = "build-base")]
    {
        let engine_root = find_engine_root().ok();
        let data_dir = resolve_engine_data_dir(app, engine_root.as_deref())?;
        std::fs::create_dir_all(&data_dir).context("Failed to create engine data dir")?;
        let models_dir = data_dir.join("models");
        let hf_cache_dir = data_dir.join("hf-cache");
        std::fs::create_dir_all(&models_dir).context("Failed to create models dir")?;
        std::fs::create_dir_all(&hf_cache_dir).context("Failed to create hf-cache dir")?;

        let model_dir = resolve_bundled_kyutai_model_dir(app)
            .or_else(|| {
                let candidate = models_dir.join("Verylicious").join("pocket-tts-ungated");
                if is_kyutai_model_dir(&candidate) {
                    Some(candidate)
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                anyhow!(
                    "Bundled Kyutai model directory not found. Expected resources/models/Verylicious/pocket-tts-ungated"
                )
            })?;

        let runtime = LocalKyutaiRuntime::new(&model_dir, &data_dir, KYUTAI_REPO, "alba")?;
        {
            let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            guard.local_kyutai = Some(Arc::new(Mutex::new(runtime)));
            guard.base_url = "local://runtime".to_string();
            guard.token.clear();
            guard.data_dir = data_dir.to_string_lossy().to_string();
            guard.models_dir = models_dir.to_string_lossy().to_string();
            guard.hf_cache_dir = hf_cache_dir.to_string_lossy().to_string();
            guard.last_job_id = None;
            guard.active_cancel_flag = None;
            guard.active_rate_steps = None;
            guard.suppressed_job_ids.clear();
            guard.selected_model = MODEL_KYUTAI.to_string();
        }

        let health = engine_health_inner(state).await?;
        let _ = app.emit_all("voicereader:engine-ready", health);

        if let Ok(mut guard) = state.lock() {
            guard.startup_error = None;
        }
        return Ok(());
    }

    #[cfg(feature = "build-full")]
    {
    let engine_root = find_engine_root().ok();

    let token = generate_token();
    let port = portpicker::pick_unused_port().ok_or_else(|| anyhow!("Failed to find a free localhost port"))?;
    let base_url = format!("http://127.0.0.1:{port}");
    let data_dir = resolve_engine_data_dir(app, engine_root.as_deref())?;
    std::fs::create_dir_all(&data_dir).context("Failed to create engine data dir")?;
    let models_dir = data_dir.join("models");
    let hf_cache_dir = data_dir.join("hf-cache");

    let (mut command, launch_target) = build_engine_launch_command(app, engine_root.as_deref(), port, &data_dir)?;
    let kyutai_model_setting = resolve_bundled_kyutai_model_dir(app)
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|| KYUTAI_REPO.to_string());
    command
        .env("SPEAK_SELECTION_ENGINE_TOKEN", &token)
        .env("VOICEREADER_SYNTH_BACKEND", "auto")
        .env("VOICEREADER_KYUTAI_MODEL", kyutai_model_setting)
        .env("VOICEREADER_KYUTAI_VOICE_PROMPT", "alba")
        .env("VOICEREADER_QWEN_MODEL", QWEN_CUSTOM_REPO)
        .env("VOICEREADER_QWEN_SPEAKER", "Ryan");

    if cfg!(target_os = "windows") {
        // FlashAttention2 is often unavailable on Windows; use SDPA directly for stable startup.
        command.env("VOICEREADER_QWEN_ATTN_IMPLEMENTATION", "sdpa");
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    if cfg!(debug_assertions) {
        command.stdout(Stdio::inherit()).stderr(Stdio::inherit());
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }

    let child = command
        .spawn()
        .with_context(|| format!("Failed to launch engine sidecar via {launch_target}"))?;

    {
        let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        guard.child = Some(child);
        guard.token = token;
        guard.base_url = base_url;
        guard.data_dir = data_dir.to_string_lossy().to_string();
        guard.models_dir = models_dir.to_string_lossy().to_string();
        guard.hf_cache_dir = hf_cache_dir.to_string_lossy().to_string();
        guard.last_job_id = None;
        guard.suppressed_job_ids.clear();
    }

    let health = wait_for_engine_health(state).await?;
    let _ = app.emit_all("voicereader:engine-ready", health);

    if let Ok(mut guard) = state.lock() {
        guard.startup_error = None;
    }

    let selected_model = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        guard.selected_model.clone()
    };
    if selected_model == MODEL_CUSTOM {
        let _ = apply_custom_model_activation(state).await;
    } else if selected_model == MODEL_KYUTAI {
        let _ = apply_kyutai_model_activation(state).await;
    }

    Ok(())
    }
}

async fn shutdown_engine(state: &Arc<Mutex<EngineState>>) {
    #[cfg(feature = "build-base")]
    {
        let mut guard = match state.lock() {
            Ok(v) => v,
            Err(_) => return,
        };
        if let Some(cancel_flag) = guard.active_cancel_flag.as_ref() {
            cancel_flag.store(true, Ordering::SeqCst);
        }
        guard.active_cancel_flag = None;
        guard.active_rate_steps = None;
        guard.local_kyutai = None;
        guard.local_audio8 = None;
        guard.audio8_device = None;
        guard.last_job_id = None;
        guard.suppressed_job_ids.clear();
        return;
    }

    #[cfg(feature = "build-full")]
    {
    let Ok((base_url, token)) = engine_endpoint(state) else {
        return;
    };

    if !base_url.is_empty() && !token.is_empty() {
        let _ = request_json(Method::POST, &format!("{base_url}/v1/quit"), &token, Some(json!({}))).await;
        sleep(Duration::from_millis(400)).await;
    }

    let mut guard = match state.lock() {
        Ok(v) => v,
        Err(_) => return,
    };

    if let Some(child) = guard.child.as_mut() {
        match child.try_wait() {
            Ok(Some(_)) => {}
            Ok(None) => {
                let _ = child.kill();
            }
            Err(_) => {
                let _ = child.kill();
            }
        }
    }
    guard.child = None;
    guard.last_job_id = None;
    guard.suppressed_job_ids.clear();
    }
}

#[cfg(feature = "build-full")]
async fn wait_for_engine_health(state: &Arc<Mutex<EngineState>>) -> Result<Value> {
    for _ in 0..100 {
        let (base_url, token, running) = {
            let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            let (running, _) = runtime_snapshot(&mut guard);
            (guard.base_url.clone(), guard.token.clone(), running)
        };

        if !running {
            return Err(anyhow!("Engine process exited during startup"));
        }

        match request_json(Method::GET, &format!("{base_url}/v1/health"), &token, None).await {
            Ok(payload) => return Ok(payload),
            Err(_) => sleep(Duration::from_millis(200)).await,
        }
    }

    Err(anyhow!("Engine did not become healthy within startup timeout"))
}

async fn apply_custom_model_activation(state: &Arc<Mutex<EngineState>>) -> Result<Value> {
    if !qwen_modes_enabled() {
        return Err(anyhow!("Qwen activation is available in Full build only."));
    }

    let (base_url, token, speaker) = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        (
            guard.base_url.clone(),
            guard.token.clone(),
            guard.selected_qwen_speaker.clone(),
        )
    };

    let payload = json!({
        "synth_backend": "qwen",
        "active_model_id": "qwen3-tts-12hz-0.6b-customvoice",
        "qwen_model_name": QWEN_CUSTOM_REPO,
        "qwen_default_speaker": speaker,
        "warmup_wait": true,
        "warmup_force": true,
        "reason": "app_custom_voice_activation",
    });

    request_json(
        Method::POST,
        &format!("{base_url}/v1/models/activate"),
        &token,
        Some(payload),
    )
    .await
}

async fn apply_kyutai_model_activation(state: &Arc<Mutex<EngineState>>) -> Result<Value> {
    #[cfg(feature = "build-base")]
    {
        let selected_voice = {
            let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            guard.selected_kyutai_voice.clone()
        };
        if !KYUTAI_VOICE_PRESETS.iter().any(|row| row.id == selected_voice) {
            return Err(anyhow!("Unsupported Kyutai preset voice: {selected_voice}"));
        }
        return engine_health_inner(state).await;
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token, voice_prompt) = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        (
            guard.base_url.clone(),
            guard.token.clone(),
            guard.selected_kyutai_voice.clone(),
        )
    };

    let payload = json!({
        "synth_backend": "kyutai",
        "active_model_id": "kyutai-pocket-tts-ungated",
        "kyutai_model_name": KYUTAI_REPO,
        "kyutai_voice_prompt": voice_prompt,
        "warmup_wait": true,
        "warmup_force": true,
        "reason": "app_kyutai_activation",
    });

    request_json(
        Method::POST,
        &format!("{base_url}/v1/models/activate"),
        &token,
        Some(payload),
    )
    .await
    }
}

async fn engine_health_inner(state: &Arc<Mutex<EngineState>>) -> Result<Value> {
    #[cfg(feature = "build-base")]
    {
        let (runtime, selected_preset, audio8_runtime) = {
            let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            (
                guard.local_kyutai.clone().ok_or_else(|| anyhow!("Kyutai Rust runtime is not initialized"))?,
                guard.selected_kyutai_voice.clone(),
                if guard.selected_model == MODEL_AUDIO8 {
                    guard.local_audio8.clone()
                } else {
                    None
                },
            )
        };
        if let Some(audio8) = audio8_runtime {
            let audio8_guard = audio8
                .lock()
                .map_err(|_| anyhow!("Audio8 runtime lock poisoned"))?;
            return Ok(audio8_guard.health_payload());
        }
        let runtime_guard = runtime
            .lock()
            .map_err(|_| anyhow!("Kyutai runtime lock poisoned"))?;
        return Ok(runtime_guard.health_payload(&selected_preset));
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token) = engine_endpoint(state)?;

    request_json(Method::GET, &format!("{base_url}/v1/health"), &token, None).await
    }
}

async fn engine_list_voices_inner(state: &Arc<Mutex<EngineState>>) -> Result<Value> {
    #[cfg(feature = "build-base")]
    {
        let runtime = local_kyutai_runtime(state)?;
        let runtime_guard = runtime
            .lock()
            .map_err(|_| anyhow!("Kyutai runtime lock poisoned"))?;
        return runtime_guard.list_voices_payload();
    }

    #[cfg(feature = "build-full")]
    {
    let (base_url, token) = engine_endpoint(state)?;

    request_json(Method::GET, &format!("{base_url}/v1/voices"), &token, None).await
    }
}

#[cfg(feature = "build-full")]
async fn update_active_job_playback_rate_full(state: &Arc<Mutex<EngineState>>, rate: f32) -> Result<()> {
    let (base_url, token, job_id) = {
        let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
        (
            guard.base_url.clone(),
            guard.token.clone(),
            guard.last_job_id.clone(),
        )
    };

    let Some(job_id) = job_id else {
        return Ok(());
    };
    if base_url.is_empty() || token.is_empty() {
        return Ok(());
    }

    let _ = request_json(
        Method::POST,
        &format!("{base_url}/v1/jobs/{job_id}/playback"),
        &token,
        Some(json!({ "rate": clamp_speak_rate(rate) })),
    )
    .await?;

    Ok(())
}

async fn request_json(method: Method, url: &str, token: &str, body: Option<Value>) -> Result<Value> {
    let client = Client::new();
    let mut request = client
        .request(method, url)
        .header("Authorization", format!("Bearer {token}"));

    if let Some(payload) = body {
        request = request.json(&payload);
    }

    let response = request.send().await.with_context(|| format!("Request failed for {url}"))?;
    let status = response.status();
    if !status.is_success() {
        let body_text = response.text().await.unwrap_or_else(|_| String::new());
        return Err(anyhow!("Request to {url} failed with status {status}: {body_text}"));
    }

    response
        .json::<Value>()
        .await
        .with_context(|| format!("Failed to decode JSON response for {url}"))
}

fn qwen_modes_enabled() -> bool {
    cfg!(feature = "build-full")
}

fn model_label(model: &str) -> &'static str {
    match model {
        MODEL_KYUTAI => "Kyutai Pocket TTS",
        MODEL_AUDIO8 => "Audio8 TTS",
        MODEL_CUSTOM => "Qwen CustomVoice",
        MODEL_BASE => "Qwen Base",
        _ => "Unknown model",
    }
}

/// What the selected model is running on. Kyutai is CPU-only; Audio8 can put its decoder
/// on a GPU; the sidecar build does not report it.
fn device_label(state: &EngineState) -> String {
    #[cfg(feature = "build-base")]
    {
        if state.selected_model == MODEL_AUDIO8 {
            if let Some((device, _)) = state.audio8_device.as_ref() {
                if device != "cpu" {
                    return "GPU + CPU".to_string();
                }
            }
        }
        return "CPU".to_string();
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = state;
        String::new()
    }
}

fn audio8_supported() -> bool {
    cfg!(feature = "build-base")
}

fn audio8_downloaded(state: &EngineState) -> bool {
    #[cfg(feature = "build-base")]
    {
        return !state.models_dir.is_empty()
            && is_audio8_model_dir(&audio8_model_dir(Path::new(&state.models_dir)));
    }

    #[cfg(not(feature = "build-base"))]
    {
        let _ = state;
        false
    }
}

fn model_options(audio8_downloaded: bool) -> Vec<ModelOption> {
    let mut options = vec![ModelOption {
        id: MODEL_KYUTAI.to_string(),
        label: "Kyutai Pocket TTS".to_string(),
        status: "ready".to_string(),
        notes: format!("Main read-aloud path ({KYUTAI_REPO})"),
    }];

    if audio8_supported() {
        options.push(ModelOption {
            id: MODEL_AUDIO8.to_string(),
            label: "Audio8 TTS 0.1B (English/Chinese)".to_string(),
            status: if audio8_downloaded { "ready" } else { "download required" }.to_string(),
            notes: "Optional download with voice cloning (Edge0/audio8-TTS-0.1B-ONNX-INT8)".to_string(),
        });
    }

    if qwen_modes_enabled() {
        options.push(ModelOption {
            id: MODEL_CUSTOM.to_string(),
            label: "Qwen CustomVoice (preset speakers)".to_string(),
            status: "ready".to_string(),
            notes: format!("Secondary path ({QWEN_CUSTOM_REPO})"),
        });
        options.push(ModelOption {
            id: MODEL_BASE.to_string(),
            label: "Qwen Base (clone path)".to_string(),
            status: "planned".to_string(),
            notes: format!("Model repo prefetched: {QWEN_BASE_REPO}"),
        });
    }

    options
}

fn speaker_presets(model: &str) -> Vec<SpeakerPreset> {
    let presets: &[SpeakerPresetRow] = match model {
        MODEL_KYUTAI => &KYUTAI_VOICE_PRESETS,
        MODEL_AUDIO8 => &AUDIO8_VOICE_PRESETS,
        _ if qwen_modes_enabled() => &QWEN_SPEAKER_PRESETS,
        _ => &KYUTAI_VOICE_PRESETS,
    };

    presets
        .iter()
        .map(|row| SpeakerPreset {
            id: row.id.to_string(),
            description: row.description.to_string(),
            native_language: row.native_language.to_string(),
        })
        .collect()
}

fn active_speaker_for_model(state: &EngineState) -> String {
    match state.selected_model.as_str() {
        MODEL_KYUTAI => state.selected_kyutai_voice.clone(),
        MODEL_AUDIO8 => AUDIO8_DEFAULT_SPEAKER.to_string(),
        _ => state.selected_qwen_speaker.clone(),
    }
}

fn normalize_optional_text(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let normalized = raw.trim().to_string();
        if normalized.is_empty() {
            None
        } else {
            Some(normalized)
        }
    })
}

fn clamp_speak_rate(rate: f32) -> f32 {
    rate.clamp(0.25, 4.0)
}

#[cfg(feature = "build-base")]
fn rate_to_steps(rate: f32) -> u32 {
    (clamp_speak_rate(rate) * 4.0).round().clamp(1.0, 16.0) as u32
}

fn runtime_snapshot(state: &mut EngineState) -> (bool, Option<u32>) {
    #[cfg(feature = "build-base")]
    {
        if state.local_kyutai.is_some() {
            return (true, None);
        }
    }
    child_runtime_snapshot(state)
}

fn child_runtime_snapshot(state: &mut EngineState) -> (bool, Option<u32>) {
    if let Some(child) = state.child.as_mut() {
        match child.try_wait() {
            Ok(Some(_)) => {
                state.child = None;
                (false, None)
            }
            Ok(None) => (true, Some(child.id())),
            Err(_) => {
                state.child = None;
                (false, None)
            }
        }
    } else {
        (false, None)
    }
}

fn find_engine_root() -> Result<PathBuf> {
    fn is_engine_root(path: &Path) -> bool {
        path.join("src").join("tts_engine").join("main.py").exists()
    }

    if let Ok(raw_override) = std::env::var("VOICEREADER_ENGINE_ROOT") {
        let trimmed = raw_override.trim();
        if !trimmed.is_empty() {
            let override_path = PathBuf::from(trimmed);
            if is_engine_root(&override_path) {
                let canonical = override_path.canonicalize().unwrap_or(override_path);
                return Ok(normalize_windows_extended_path(canonical));
            }
        }
    }

    let mut bases: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        bases.push(cwd);
    }
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            bases.push(exe_dir.to_path_buf());
        }
    }

    for base in bases {
        let mut cursor: Option<&Path> = Some(base.as_path());
        for _ in 0..=7 {
            let Some(dir) = cursor else {
                break;
            };

            if is_engine_root(dir) {
                let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
                return Ok(normalize_windows_extended_path(canonical));
            }

            let candidate = dir.join("tts-engine");
            if is_engine_root(&candidate) {
                let canonical = candidate.canonicalize().unwrap_or(candidate);
                return Ok(normalize_windows_extended_path(canonical));
            }

            cursor = dir.parent();
        }
    }

    Err(anyhow!(
        "Unable to locate tts-engine directory. Set VOICEREADER_ENGINE_ROOT or place tts-engine near the app."
    ))
}

fn resolve_engine_data_dir(_app: &AppHandle, _engine_root: Option<&Path>) -> Result<PathBuf> {
    if let Ok(raw_override) = std::env::var("VOICEREADER_DATA_DIR") {
        let trimmed = raw_override.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            return Ok(normalize_windows_extended_path(path));
        }
    }

    #[cfg(debug_assertions)]
    {
        let root = _engine_root.ok_or_else(|| {
            anyhow!("Unable to locate tts-engine directory while running in debug mode")
        })?;
        return Ok(normalize_windows_extended_path(root.join(".data")));
    }

    #[cfg(not(debug_assertions))]
    {
        let app_data_dir = _app
            .path_resolver()
            .app_local_data_dir()
            .ok_or_else(|| anyhow!("Failed to resolve app_local_data_dir for engine storage"))?;
        return Ok(normalize_windows_extended_path(app_data_dir.join("data")));
    }
}

#[cfg(feature = "build-full")]
fn build_engine_launch_command(
    app: &AppHandle,
    engine_root: Option<&Path>,
    port: u16,
    data_dir: &Path,
) -> Result<(Command, String)> {
    #[cfg(debug_assertions)]
    let _ = app;

    #[cfg(not(debug_assertions))]
    {
        if let Some(sidecar_path) = resolve_bundled_engine_executable(app) {
            let data_dir_str = data_dir
                .to_str()
                .ok_or_else(|| anyhow!("Invalid engine data dir path"))?;
            let mut command = Command::new(&sidecar_path);
            command.args(["--server", "--port", &port.to_string(), "--data-dir", data_dir_str]);
            return Ok((command, sidecar_path.to_string_lossy().to_string()));
        }
    }

    let root = engine_root.ok_or_else(|| anyhow!("Unable to locate tts-engine directory"))?;
    let python_executable = resolve_python_executable(root);
    let data_dir_str = data_dir
        .to_str()
        .ok_or_else(|| anyhow!("Invalid engine data dir path"))?;
    let mut command = Command::new(&python_executable);
    command
        .args([
            "-m",
            "tts_engine",
            "--server",
            "--port",
            &port.to_string(),
            "--data-dir",
            data_dir_str,
        ])
        .current_dir(root)
        .env("PYTHONPATH", root.join("src"));
    Ok((command, python_executable))
}

/// The directories searched for files that ship with the app, most likely first.
fn bundled_search_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for candidate in [
                exe_dir.to_path_buf(),
                exe_dir.join("binaries"),
                exe_dir.join("resources"),
                exe_dir.join("resources").join("binaries"),
            ] {
                if seen.insert(candidate.clone()) {
                    dirs.push(candidate);
                }
            }
        }
    }
    if let Some(resource_dir) = app.path_resolver().resource_dir() {
        for candidate in [resource_dir.clone(), resource_dir.join("binaries")] {
            if seen.insert(candidate.clone()) {
                dirs.push(candidate);
            }
        }
    }

    dirs
}

fn resolve_bundled_kyutai_model_dir(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(raw_override) = std::env::var("VOICEREADER_BUNDLED_KYUTAI_MODEL_DIR") {
        let trimmed = raw_override.trim();
        if !trimmed.is_empty() {
            let override_path = PathBuf::from(trimmed);
            if is_kyutai_model_dir(&override_path) {
                return Some(normalize_windows_extended_path(override_path));
            }
        }
    }

    let dirs = bundled_search_dirs(app);

    for dir in dirs {
        let candidate = dir
            .join("models")
            .join("Verylicious")
            .join("pocket-tts-ungated");
        if is_kyutai_model_dir(&candidate) {
            return Some(normalize_windows_extended_path(candidate));
        }
    }

    None
}

fn is_kyutai_model_dir(path: &Path) -> bool {
    path.join("voicereader-pocket-tts.yaml").exists()
        && path.join("tts_b6369a24.safetensors").exists()
        && path.join("tokenizer.model").exists()
        && path.join("embeddings").join("alba.safetensors").exists()
}

#[cfg(not(debug_assertions))]
#[cfg(feature = "build-full")]
fn resolve_bundled_engine_executable(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(raw_override) = std::env::var("VOICEREADER_ENGINE_EXECUTABLE") {
        let trimmed = raw_override.trim();
        if !trimmed.is_empty() {
            let override_path = PathBuf::from(trimmed);
            if override_path.exists() {
                return Some(normalize_windows_extended_path(override_path));
            }
        }
    }

    let dirs = bundled_search_dirs(app);

    let sidecar_exe = sidecar_executable_filename();
    let sidecar_triple_dir = format!("tts-engine-{}", current_target_triple());

    for dir in &dirs {
        // Prefer onedir runtime layout first to avoid onefile extraction failures on locked-down machines.
        let onedir_candidates = [
            dir.join(&sidecar_triple_dir).join(sidecar_exe),
            dir.join("tts-engine").join(sidecar_exe),
        ];
        for candidate in onedir_candidates {
            if candidate.is_file() {
                return Some(normalize_windows_extended_path(candidate));
            }
        }
    }

    for dir in dirs {
        if let Some(found) = find_sidecar_in_dir(&dir) {
            return Some(normalize_windows_extended_path(found));
        }
    }

    None
}

#[cfg(not(debug_assertions))]
#[cfg(feature = "build-full")]
fn find_sidecar_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.is_file() {
            let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
            if is_sidecar_filename(&name) {
                return Some(path);
            }
            continue;
        }

        if !path.is_dir() {
            continue;
        }

        let nested_entries = std::fs::read_dir(&path).ok()?;
        for nested in nested_entries {
            let nested = nested.ok()?;
            let nested_path = nested.path();
            if !nested_path.is_file() {
                continue;
            }
            let name = nested_path.file_name()?.to_string_lossy().to_ascii_lowercase();
            if is_sidecar_filename(&name) {
                return Some(nested_path);
            }
        }
    }
    None
}

#[cfg(not(debug_assertions))]
#[cfg(feature = "build-full")]
fn is_sidecar_filename(name: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        return name == "tts-engine.exe" || (name.starts_with("tts-engine-") && name.ends_with(".exe"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        name == "tts-engine" || name.starts_with("tts-engine-")
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn current_target_triple() -> &'static str {
    "x86_64-pc-windows-msvc"
}

#[cfg(all(target_os = "windows", target_arch = "aarch64", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn current_target_triple() -> &'static str {
    "aarch64-pc-windows-msvc"
}

#[cfg(all(target_os = "macos", target_arch = "x86_64", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn current_target_triple() -> &'static str {
    "x86_64-apple-darwin"
}

#[cfg(all(target_os = "macos", target_arch = "aarch64", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn current_target_triple() -> &'static str {
    "aarch64-apple-darwin"
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn current_target_triple() -> &'static str {
    "x86_64-unknown-linux-gnu"
}

#[cfg(all(target_os = "linux", target_arch = "aarch64", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn current_target_triple() -> &'static str {
    "aarch64-unknown-linux-gnu"
}

#[cfg(all(target_os = "windows", not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn sidecar_executable_filename() -> &'static str {
    "tts-engine.exe"
}

#[cfg(all(not(target_os = "windows"), not(debug_assertions)))]
#[cfg(feature = "build-full")]
fn sidecar_executable_filename() -> &'static str {
    "tts-engine"
}

#[cfg(feature = "build-full")]
fn resolve_python_executable(engine_root: &Path) -> String {
    #[cfg(target_os = "windows")]
    {
        let venv_python = engine_root.join(".venv").join("Scripts").join("python.exe");
        if venv_python.exists() {
            return venv_python.to_string_lossy().to_string();
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let venv_python = engine_root.join(".venv").join("bin").join("python");
        if venv_python.exists() {
            return venv_python.to_string_lossy().to_string();
        }
    }

    "python".to_string()
}

fn normalize_windows_extended_path(path: PathBuf) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let raw = path.to_string_lossy();
        if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{stripped}"));
        }
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

#[cfg(feature = "build-full")]
fn generate_token() -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(48)
        .map(char::from)
        .collect()
}

/// Where the sidecar listens and the token it expects.
fn engine_endpoint(state: &Arc<Mutex<EngineState>>) -> Result<(String, String)> {
    let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
    Ok((guard.base_url.clone(), guard.token.clone()))
}

/// The in-process Kyutai runtime, which also owns the saved voices.
#[cfg(feature = "build-base")]
fn local_kyutai_runtime(state: &Arc<Mutex<EngineState>>) -> Result<Arc<Mutex<LocalKyutaiRuntime>>> {
    let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
    guard
        .local_kyutai
        .clone()
        .ok_or_else(|| anyhow!("Kyutai Rust runtime is not initialized"))
}

fn emit_error(app: &AppHandle, message: &str) {
    let _ = app.emit_all(
        "voicereader:error",
        ErrorPayload {
            message: message.to_string(),
        },
    );
}

fn to_cmd_error(err: anyhow::Error) -> String {
    format!("{err:#}")
}

impl Drop for SharedState {
    fn drop(&mut self) {
        let state = self.inner.clone();
        tauri::async_runtime::block_on(async {
            shutdown_engine(&state).await;
        });
    }
}

/// Stops the Assistant's llama-server and microphone, if running. Safe to call more than once.
fn shutdown_assistant(_app: &AppHandle) {
    end_assistant_mic(_app, "exit");
    #[cfg(feature = "build-base")]
    if let Some(assistant) = _app.try_state::<crate::assistant_backend::AssistantState>() {
        assistant.shutdown();
    }
}

#[allow(clippy::needless_pass_by_value)]
pub fn handle_run_event(app: &AppHandle, event: &RunEvent) {
    match event {
        RunEvent::WindowEvent { label, event, .. } => {
            if label == "main"
                && matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                )
            {
                if let Some(toolbar_window) = app.get_window(TOOLBAR_WINDOW_LABEL) {
                    let _ = toolbar_window.close();
                }
                // `AppHandle::exit` ends the process directly, so the exit events below never
                // run on this path: stop the Assistant's llama-server here as well.
                shutdown_assistant(app);
                app.exit(0);
            }
        }
        RunEvent::ExitRequested { .. } | RunEvent::Exit => {
            #[cfg(feature = "build-base")]
            crate::recording_export::clear_audio();
            shutdown_assistant(app);
            if let Some(state) = app.try_state::<SharedState>() {
                let state = state.inner.clone();
                tauri::async_runtime::block_on(async {
                    shutdown_engine(&state).await;
                });
            }
        }
        _ => {}
    }
}

/// The text-to-speech engine one Assistant voice answer speaks with, chosen at its start.
#[cfg(feature = "build-base")]
enum AssistantVoiceEngine {
    Kyutai { runtime: Arc<Mutex<LocalKyutaiRuntime>>, preset: String },
    Audio8(Arc<Mutex<LocalAudio8Runtime>>),
}

/// One Assistant voice answer as a single playback job (plan §6, §8). Phrases are synthesised
/// one at a time under the same `job_id`, so the player keeps one audio stream across them,
/// and the TTS runtime lock is held for one phrase only, never while waiting for model text.
/// The job registers as the active job, so a read-aloud request cancels it (plan §6.2) and
/// it cancels a read-aloud job that was playing.
#[cfg(feature = "build-base")]
pub(crate) struct AssistantSpeechJob {
    app: AppHandle,
    state: Arc<Mutex<EngineState>>,
    job_id: String,
    cancel: Arc<AtomicBool>,
    rate_steps: Arc<AtomicU32>,
    engine: AssistantVoiceEngine,
    voice_id: String,
    chunk_max_chars: u32,
    volume: f32,
    next_chunk: Arc<std::sync::atomic::AtomicUsize>,
    finished: AtomicBool,
}

#[cfg(feature = "build-base")]
impl AssistantSpeechJob {
    /// Picks the Read aloud model, voice and settings, stops any read-aloud playing, and
    /// announces the job to the player as a streaming ("assistant") job.
    async fn start(app: &AppHandle, state: &Arc<Mutex<EngineState>>) -> Result<Self> {
        ensure_engine_ready(app, state).await?;
        let (voice_id, selected_model, settings, preset) = {
            let guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            (
                guard.selected_voice_id.clone(),
                guard.selected_model.clone(),
                guard.speak_settings.clone(),
                guard.selected_kyutai_voice.clone(),
            )
        };
        let engine = if selected_model == MODEL_AUDIO8 {
            AssistantVoiceEngine::Audio8(ensure_audio8_loaded(state).await?)
        } else {
            AssistantVoiceEngine::Kyutai { runtime: local_kyutai_runtime(state)?, preset }
        };
        let job_id = Uuid::new_v4().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let rate_steps = Arc::new(AtomicU32::new(rate_to_steps(settings.rate)));
        {
            let mut guard = state.lock().map_err(|_| anyhow!("State lock poisoned"))?;
            if let Some(previous) = guard.active_cancel_flag.replace(cancel.clone()) {
                previous.store(true, Ordering::SeqCst);
            }
            guard.active_rate_steps = Some(rate_steps.clone());
            guard.last_job_id = Some(job_id.clone());
            guard.suppressed_job_ids.remove(&job_id);
        }
        let _ = app.emit_all(
            "voicereader:job-started",
            JobStartedPayload {
                job_id: job_id.clone(),
                ws_url: format!("local://stream/{job_id}"),
                source: "assistant".to_string(),
                source_window: String::new(),
                rate: settings.rate,
                rate_applied_by_player: crate::audio_pipeline::player_applies_rate(),
                kind: Some("assistant"),
            },
        );
        let _ = app.emit_all("voicereader:ws-event", json!({"type": "JOB_STARTED", "job_id": job_id.clone()}));
        Ok(Self {
            app: app.clone(),
            state: state.clone(),
            job_id,
            cancel,
            rate_steps,
            engine,
            voice_id,
            chunk_max_chars: settings.chunk_max_chars,
            volume: settings.volume,
            next_chunk: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            finished: AtomicBool::new(false),
        })
    }

    pub(crate) fn job_id(&self) -> &str {
        &self.job_id
    }

    /// True once read-aloud (or anything else) cancelled this job, or [`Self::cancel`] ran.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Synthesises one phrase and streams its audio, tagged with `seq`. Blocking: call it from
    /// a blocking thread. Returns `Ok(false)` when the job was cancelled.
    pub(crate) fn speak_phrase(&self, seq: u32, text: &str) -> Result<bool> {
        if self.is_cancelled() {
            return Ok(false);
        }
        let app = self.app.clone();
        let job_id = self.job_id.clone();
        let next_chunk = self.next_chunk.clone();
        let on_chunk = move |_index: usize, pcm: &[i16], sample_rate: u32| -> Result<()> {
            let mut bytes = Vec::with_capacity(pcm.len() * 2);
            for sample in pcm {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            let chunk_index = next_chunk.fetch_add(1, Ordering::SeqCst);
            let _ = app.emit_all(
                "voicereader:ws-event",
                json!({
                    "type": "AUDIO_CHUNK",
                    "job_id": job_id.clone(),
                    "chunk_index": chunk_index,
                    "phrase_seq": seq,
                    "audio": {
                        "format": "pcm_s16le",
                        "sample_rate": sample_rate,
                        "channels": 1,
                        "data_base64": BASE64_STANDARD.encode(&bytes),
                    }
                }),
            );
            Ok(())
        };
        let (end, _had_audio) = match &self.engine {
            AssistantVoiceEngine::Audio8(runtime) => runtime
                .lock()
                .map_err(|_| anyhow!("Audio8 runtime lock poisoned"))?
                .stream_synthesize(&self.voice_id, text, self.chunk_max_chars, self.volume, &self.cancel, &self.rate_steps, on_chunk)?,
            AssistantVoiceEngine::Kyutai { runtime, preset } => runtime
                .lock()
                .map_err(|_| anyhow!("Kyutai runtime lock poisoned"))?
                .stream_synthesize(
                    &self.voice_id,
                    preset,
                    text,
                    self.chunk_max_chars,
                    self.volume,
                    &self.cancel,
                    &self.rate_steps,
                    on_chunk,
                )?,
        };
        let done = matches!(end, LocalJobEndState::Done) && !self.is_cancelled();
        if done {
            // The player marks where this phrase ends only now: a phrase arrives in several
            // audio chunks, so no single chunk can say it is the last (Codex F2).
            let _ = self.app.emit_all(
                "voicereader:ws-event",
                json!({"type": "PHRASE_DONE", "job_id": self.job_id.clone(), "phrase_seq": seq}),
            );
        }
        Ok(done)
    }

    /// Ends the job once: the player plays out what is queued (`JOB_DONE`), or drops it
    /// (`JOB_CANCELED`). Clears the active-job flags if they are still this job's.
    pub(crate) fn finish(&self) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        let terminal = if self.is_cancelled() { "JOB_CANCELED" } else { "JOB_DONE" };
        let _ = self.app.emit_all("voicereader:ws-event", json!({"type": terminal, "job_id": self.job_id.clone()}));
        if let Ok(mut guard) = self.state.lock() {
            if guard.last_job_id.as_deref() == Some(self.job_id.as_str()) {
                guard.last_job_id = None;
            }
            if guard.active_cancel_flag.as_ref().is_some_and(|flag| Arc::ptr_eq(flag, &self.cancel)) {
                guard.active_cancel_flag = None;
                guard.active_rate_steps = None;
            }
        }
    }
}

#[cfg(feature = "build-base")]
impl Drop for AssistantSpeechJob {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Starts an Assistant voice answer's playback job; see [`AssistantSpeechJob`].
#[cfg(feature = "build-base")]
pub(crate) async fn start_assistant_speech(app: &AppHandle) -> Result<AssistantSpeechJob> {
    let state = app.state::<SharedState>().inner.clone();
    AssistantSpeechJob::start(app, &state).await
}

#[cfg(all(test, feature = "build-base"))]
mod delete_repo_dir_tests {
    use super::delete_repo_dir;

    #[test]
    fn deletes_the_repo_and_an_empty_org_folder_only() {
        let root = tempfile::tempdir().unwrap();
        let models = root.path();
        std::fs::create_dir_all(models.join("org/model/sub")).unwrap();
        std::fs::write(models.join("org/model/sub/weights.bin"), b"x").unwrap();
        std::fs::create_dir_all(models.join("org/other")).unwrap();
        delete_repo_dir(models, "org/model").unwrap();
        assert!(!models.join("org/model").exists());
        assert!(models.join("org/other").exists(), "a sibling model must survive");
        delete_repo_dir(models, "org/other").unwrap();
        assert!(!models.join("org").exists(), "an empty org folder is removed");
        // Missing folders are fine; odd names are refused.
        delete_repo_dir(models, "org/model").unwrap();
        for bad in ["..", "org", "org/..", "a/b/c", "/abs"] {
            assert!(delete_repo_dir(models, bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_folders() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("model")).unwrap();
        std::fs::write(outside.path().join("model/keep.bin"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("org")).unwrap();
        assert!(delete_repo_dir(root.path(), "org/model").is_err());
        assert!(outside.path().join("model/keep.bin").exists());
    }
}

