//! Pinned llama.cpp backend build and the curated Assistant model catalogue
//! (plan §4.1, §4.2, §5.1). Everything here is compiled in; nothing looks up "latest".

use serde::Serialize;

/// The llama.cpp build tag this release installs. A stable llama.cpp release carries no
/// binaries: it names the nightly build made from the same commit, whose files are used.
/// This tag names the install folder and the download, and pins the qualification reports.
pub(crate) const BACKEND_VERSION: &str = "b13368";

/// The stable release that [`BACKEND_VERSION`] is, for display.
pub(crate) const BACKEND_RELEASE: &str = "v1.2.0";

/// Populated only after the pinned 12-case/three-seed tool evaluation passes.
/// A model remains usable with tools after the explicit reliability warning.
pub(crate) const TOOLS_VERIFIED_MODELS: &[&str] = &["gemma-4-e2b", "gemma-4-e4b", "gemma-4-12b", "gemma-4-26b-a4b", "inkling-2-mini"];

const BACKEND_RELEASE_URL: &str = "https://github.com/ggml-org/llama.cpp/releases/download";

/// One downloadable file with its pinned size and SHA-256 (lowercase hex).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PinnedFile {
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl PinnedFile {
    /// Download URL of a backend release asset.
    pub(crate) fn url(&self) -> String {
        format!("{BACKEND_RELEASE_URL}/{BACKEND_VERSION}/{}", self.file)
    }
}

const BACKEND_WINDOWS_X64: PinnedFile = PinnedFile {
    file: "llama-b13368-bin-win-vulkan-x64.zip",
    size: 30_696_248,
    sha256: "77549767d85ad0fa04d8c5823394baad7b24ee032e2f444b065c65d51e125a07",
};

const BACKEND_MACOS_ARM64: PinnedFile = PinnedFile {
    file: "llama-b13368-bin-macos-arm64.tar.gz",
    size: 17_629_551,
    sha256: "615d610946ca893197d29d6fe4fced29db4a65aafc06c6883617902cdf8b066c",
};

/// Backend archive for an `std::env::consts::{OS, ARCH}` pair; `None` when unsupported
/// (Intel Mac, Windows arm64, Linux).
pub(crate) fn backend_asset_for(os: &str, arch: &str) -> Option<&'static PinnedFile> {
    match (os, arch) {
        ("windows", "x86_64") => Some(&BACKEND_WINDOWS_X64),
        ("macos", "aarch64") => Some(&BACKEND_MACOS_ARM64),
        _ => None,
    }
}

/// Backend archive for the running platform.
pub(crate) fn backend_asset() -> Option<&'static PinnedFile> {
    backend_asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ModelTier {
    Small,
    Mid,
    Large,
    ExtraLarge,
}

/// How a model's thinking is switched on and off. Kept as data so a future model can use a
/// different mechanism (plan §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThinkingControl {
    /// A boolean chat-template kwarg, passed as `chat_template_kwargs: {<name>: bool}`.
    ChatTemplateKwarg(&'static str),
    /// The template takes a `reasoning_effort` word instead; these are the words sent for
    /// thinking on and off.
    ReasoningEffort { on: &'static str, off: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CatalogueModel {
    pub id: &'static str,
    pub label: &'static str,
    pub tier: ModelTier,
    pub repo: &'static str,
    /// Hugging Face commit the files are downloaded from, never `main`.
    pub revision: &'static str,
    pub weights: PinnedFile,
    /// Vision projector, passed to llama-server as `--mmproj`.
    pub mmproj: PinnedFile,
    /// Tokens one image is assumed to cost when fitting the context.
    pub image_token_estimate: u32,
    pub thinking: ThinkingControl,
    /// The context length the model was trained for (`<arch>.context_length` in its GGUF).
    pub max_context: u32,
    pub memory: MemoryEstimate,
    /// The sampling settings the model's publisher recommends; the panel's defaults.
    pub sampling: SamplingDefaults,
    /// Extra lines for the app's tools policy, for a model that needs them to use tools
    /// reliably. Empty for models that qualify without. Appended right after the policy, and
    /// part of the text the qualification report pins, so changing it needs a new report.
    pub tools_guidance: &'static str,
    /// The model only uses tools reliably while it thinks, so thinking is on for any turn with
    /// tools, whatever the Think toggle says. Qualification runs the same way.
    pub tools_need_thinking: bool,
    /// Whether the Models page may recommend it. False for a model that is worth offering but
    /// is not the best first choice on hardware that can run it.
    pub recommendable: bool,
}

/// Sampling settings sent with each request. llama.cpp's own defaults (temperature 0.8,
/// top-k 40, min-p 0.05) are generic, not what these models were tuned for.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub(crate) struct SamplingDefaults {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub min_p: f32,
    pub repeat_penalty: f32,
}

/// From the Gemma 4 model cards: "temperature=1.0, top_p=0.95, top_k=64" for all uses.
const GEMMA4_SAMPLING: SamplingDefaults =
    SamplingDefaults { temperature: 1.0, top_p: 0.95, top_k: 64, min_p: 0.0, repeat_penalty: 1.0 };

/// From Unsloth's Inkling 2 Mini guide: temperature 1.0 and every other filter off.
const INKLING2_SAMPLING: SamplingDefaults =
    SamplingDefaults { temperature: 1.0, top_p: 1.0, top_k: 0, min_p: 0.0, repeat_penalty: 1.0 };

/// Gemma 4 E2B answers from memory instead of calling a tool, in Voice: for a stock price,
/// the news, or a page it says "I can search the web" and stops. Measured on the recorded cases
/// (thinking off): without these lines Voice passes 9 of 12 (stock 0/3, page 0/3, news 1/3);
/// with them 12 of 12, and on nine seeds not used for tuning Chat 108/108 and Voice 105/108.
///
/// E4B needs them as well. Its quantization-aware weights made up the weather in Voice without
/// calling the tool (5 of 6 fresh seeds), and the earlier weights failed the spoken stock
/// question on all 6; with these lines Voice passes 35 of 36. The 12B and 26B need nothing.
/// See `docs/assistant/tools.md`.
const GEMMA_EDGE_TOOLS_GUIDANCE: &str = " Never state a current price, weather, news item or date from memory, and never offer to search instead of searching: call the matching tool first and answer only from its result. web_search finds current information of any kind, including stock prices and news. When the user gives a web address, call fetch_page. If the user does not name a place for the weather, ask which place; never choose one. For any weather question call get_weather. Call run_python when the user asks for Python or for a long exact calculation; answer simple arithmetic yourself. When a tool is needed, call it right away in this reply instead of saying that you will or asking for more details. \"What time is it?\" is a complete question: call get_time with place \"local\". Only the weather without a city needs a question. One sum, product or percentage never needs a tool: work it out yourself.";

/// Memory the server needs for a model, linear in context length. Split into two pools,
/// because on a discrete GPU part of a model stays in system RAM (plan §5.3).
///
/// Measured figures come from llama-server's own buffer report (weights, KV cache, compute
/// buffers and the projector's worst case) at 8K and 32K context. A model
/// not measured yet is calculated from its GGUF layout and says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub(crate) struct MemoryEstimate {
    pub gpu_fixed_mib: u32,
    pub gpu_mib_per_1k_ctx: u32,
    pub host_fixed_mib: u32,
    pub host_mib_per_1k_ctx: u32,
    pub measured: bool,
}

impl MemoryEstimate {
    /// `(gpu_mib, host_mib)` for a context of `ctx_size` tokens.
    pub(crate) fn at(&self, ctx_size: u32) -> (u32, u32) {
        let thousands = ctx_size.div_ceil(1024);
        (
            self.gpu_fixed_mib + self.gpu_mib_per_1k_ctx * thousands,
            self.host_fixed_mib + self.host_mib_per_1k_ctx * thousands,
        )
    }
}

impl CatalogueModel {
    /// Weights first, then the projector: the order files are downloaded in.
    pub(crate) fn files(&self) -> [&PinnedFile; 2] {
        [&self.weights, &self.mmproj]
    }

    pub(crate) fn download_bytes(&self) -> u64 {
        self.weights.size + self.mmproj.size
    }

    pub(crate) fn file_url(&self, file: &PinnedFile) -> String {
        format!("https://huggingface.co/{}/resolve/{}/{}", self.repo, self.revision, file.file)
    }
}

const ENABLE_THINKING: ThinkingControl = ThinkingControl::ChatTemplateKwarg("enable_thinking");
/// Measured with llama-server: a 1024x768 image (the page downscales to at most 1024 px)
/// costs 338 tokens on Gemma 4 E4B and 12B (329 on the MiniCPM model dropped from the catalogue).
/// 512 leaves room for other shapes, and E2B uses the same vision tower design.
const IMAGE_TOKEN_ESTIMATE: u32 = 512;

/// The catalogue in display order, smallest first: small to extra large. The
/// recommendation walks it from the end, so keep it sorted by memory at 32K context.
pub(crate) const MODELS: [CatalogueModel; 5] = [
    CatalogueModel {
        id: "gemma-4-e2b",
        label: "Gemma 4 E2B",
        tier: ModelTier::Small,
        repo: "unsloth/gemma-4-E2B-it-GGUF",
        revision: "0314792d7f1f7e229411f620751375812bb9faf2",
        weights: PinnedFile {
            file: "gemma-4-E2B-it-UD-Q4_K_XL.gguf",
            size: 3_184_496_736,
            sha256: "b52f438017efaec5debf1c0d8be690571e212a07c312f1102bbce927258cfc32",
        },
        mmproj: PinnedFile {
            file: "mmproj-F16.gguf",
            size: 985_654_080,
            sha256: "140be8d7849741f88c50757d529b84373ee8e27052cc2236855b537f4a8215fa",
        },
        image_token_estimate: IMAGE_TOKEN_ESTIMATE,
        thinking: ENABLE_THINKING,
        max_context: 131_072,
        // Measured on Windows (RTX 5090, Vulkan, b11718): 2.74 GiB GPU + 1.81 GiB host at 8K,
        // 2.90 + 1.83 at 32K. The per-layer embedding tables (1.76 GiB) stay in system RAM, as
        // on E4B, so the GPU share is small but the host share is not.
        memory: MemoryEstimate {
            gpu_fixed_mib: 2748,
            gpu_mib_per_1k_ctx: 7,
            host_fixed_mib: 1842,
            host_mib_per_1k_ctx: 1,
            measured: true,
        },
        sampling: GEMMA4_SAMPLING,
        tools_guidance: GEMMA_EDGE_TOOLS_GUIDANCE,
        tools_need_thinking: false,
        recommendable: true,
    },
    CatalogueModel {
        id: "gemma-4-e4b",
        label: "Gemma 4 E4B",
        tier: ModelTier::Mid,
        repo: "unsloth/gemma-4-E4B-it-qat-GGUF",
        revision: "8c5a9e4fd5482e2be20fe0bf013b4c262a8f4265",
        weights: PinnedFile {
            file: "gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf",
            size: 4_215_695_776,
            sha256: "df0fd4ee07072c607c29a0a1cb4f98918426cca12f45a2776bdd6ee6d09a4de3",
        },
        mmproj: PinnedFile {
            file: "mmproj-F16.gguf",
            size: 990_372_672,
            sha256: "6a255159ee4b01b304f633a57f017dd7d5a69d30fff52abb2614bf0813cef034",
        },
        image_token_estimate: IMAGE_TOKEN_ESTIMATE,
        thinking: ENABLE_THINKING,
        max_context: 131_072,
        // Measured (Windows, RTX 5090, Vulkan, b13368): 3.80 GiB GPU + 1.88 GiB host at 8K,
        // 4.20 + 1.90 at 32K. The per-layer embedding tables (1.8 GiB) stay in system RAM.
        memory: MemoryEstimate {
            gpu_fixed_mib: 3756,
            gpu_mib_per_1k_ctx: 17,
            host_fixed_mib: 1915,
            host_mib_per_1k_ctx: 1,
            measured: true,
        },
        sampling: GEMMA4_SAMPLING,
        tools_guidance: GEMMA_EDGE_TOOLS_GUIDANCE,
        tools_need_thinking: false,
        recommendable: true,
    },
    CatalogueModel {
        id: "gemma-4-12b",
        label: "Gemma 4 12B",
        tier: ModelTier::Large,
        repo: "unsloth/gemma-4-12b-it-qat-GGUF",
        revision: "980b060c40a8539ac159e0501a3e0f66a6365af3",
        weights: PinnedFile {
            file: "gemma-4-12B-it-qat-UD-Q4_K_XL.gguf",
            size: 6_716_356_800,
            sha256: "90fd44e29e0d7cffeb0fd00dc73cfdab9ed0b0e95306ecf7821ea634c940c370",
        },
        mmproj: PinnedFile {
            file: "mmproj-F16.gguf",
            size: 175_115_840,
            sha256: "ecc4e93128da8363b7dbf2193eab98cf1142353f52ceaa0c95c0872997aaadd3",
        },
        image_token_estimate: IMAGE_TOKEN_ESTIMATE,
        thinking: ENABLE_THINKING,
        max_context: 262_144,
        // Measured as above: 7.29 GiB GPU + 0.57 GiB host at 8K, 7.69 + 0.59 at 32K.
        memory: MemoryEstimate {
            gpu_fixed_mib: 7326,
            gpu_mib_per_1k_ctx: 17,
            host_fixed_mib: 573,
            host_mib_per_1k_ctx: 1,
            measured: true,
        },
        sampling: GEMMA4_SAMPLING,
        tools_guidance: "",
        tools_need_thinking: false,
        recommendable: true,
    },
    CatalogueModel {
        id: "gemma-4-26b-a4b",
        label: "Gemma 4 26B A4B",
        tier: ModelTier::ExtraLarge,
        repo: "unsloth/gemma-4-26B-A4B-it-qat-GGUF",
        revision: "7b92b5b28818151e8669af2e45e88d6086f490dd",
        weights: PinnedFile {
            file: "gemma-4-26B-A4B-it-qat-UD-Q4_K_XL.gguf",
            size: 14_249_047_104,
            sha256: "a7c5bc715f5ff8e99a3e8901ce7d2b42b402c669bf24f7c5250747633d0f5891",
        },
        mmproj: PinnedFile {
            file: "mmproj-F16.gguf",
            size: 1_193_058_784,
            sha256: "d00f211a7d4f7fb19bd9b75d8e9342eccffb5920b08fd9562167560fdfcc5dd1",
        },
        image_token_estimate: IMAGE_TOKEN_ESTIMATE,
        thinking: ENABLE_THINKING,
        max_context: 262_144,
        // Measured as above: 15.1 GiB GPU + 0.42 GiB host at 8K, 15.6 + 0.44 at 32K.
        memory: MemoryEstimate {
            gpu_fixed_mib: 15290,
            gpu_mib_per_1k_ctx: 21,
            host_fixed_mib: 421,
            host_mib_per_1k_ctx: 1,
            measured: true,
        },
        sampling: GEMMA4_SAMPLING,
        tools_guidance: "",
        tools_need_thinking: false,
        recommendable: true,
    },
    CatalogueModel {
        id: "inkling-2-mini",
        label: "Inkling 2 Mini",
        tier: ModelTier::ExtraLarge,
        repo: "unsloth/Inkling-2-Mini-GGUF",
        revision: "8078d149286eec7193795413b9e0643da6d11fa1",
        weights: PinnedFile {
            file: "Inkling-2-Mini-UD-Q4_K_XL.gguf",
            size: 17_629_760_736,
            sha256: "e64276656f072e9b2197a61723667cbdb71da66a716ffd966e572c21088f3cd3",
        },
        mmproj: PinnedFile {
            file: "mmproj-F16.gguf",
            size: 639_348_160,
            sha256: "3bff75ffeb2d6e0371ba7bd42e30d26a7d98aea681fa44b03b5a20891cfa2c5f",
        },
        image_token_estimate: 768,
        thinking: ThinkingControl::ReasoningEffort { on: "high", off: "none" },
        max_context: 1_048_576,
        // Measured as above: 17.3 GiB GPU + 0.50 GiB host at 8K, 18.2 + 0.57 at 32K.
        memory: MemoryEstimate {
            gpu_fixed_mib: 17473,
            gpu_mib_per_1k_ctx: 35,
            host_fixed_mib: 484,
            host_mib_per_1k_ctx: 3,
            measured: true,
        },
        sampling: INKLING2_SAMPLING,
        tools_guidance: "",
        tools_need_thinking: false,
        // It reasons before every answer even with thinking off, so Voice replies start late.
        recommendable: false,
    },
];

/// A model file for automatic turn-taking (plan §7.4), pinned like everything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TurnModelFile {
    pub url: &'static str,
    /// Saved under this name in `<assistant root>/turn/`.
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Smart Turn v3.2 (CPU, int8; BSD-2-Clause), from `pipecat-ai/smart-turn-v3`.
pub(crate) const SMART_TURN_MODEL: TurnModelFile = TurnModelFile {
    url: "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/f766f81d3cfdf7737ac64aad813d91bbfd56bf93/smart-turn-v3.2-cpu.onnx",
    file: "smart-turn-v3.2-cpu.onnx",
    size: 8_679_182,
    sha256: "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f",
};

/// Silero VAD (MIT), from `onnx-community/silero-vad`.
pub(crate) const SILERO_VAD_MODEL: TurnModelFile = TurnModelFile {
    url: "https://huggingface.co/onnx-community/silero-vad/resolve/e71cae966052b992a7eca6b17738916ce0eca4ec/onnx/model.onnx",
    file: "silero-vad.onnx",
    size: 2_243_022,
    sha256: "a4a068cd6cf1ea8355b84327595838ca748ec29a25bc91fc82e6c299ccdc5808",
};

pub(crate) fn models() -> &'static [CatalogueModel] {
    &MODELS
}

pub(crate) fn model_by_id(id: &str) -> Option<&'static CatalogueModel> {
    MODELS.iter().find(|model| model.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_tools_require_current_pins_and_passing_recorded_qualification() {
        use sha2::{Digest, Sha256};
        let reports = [
            // Qualified with the app's defaults: Chat thinks, Voice does not.
            ("gemma-4-e2b", include_str!("../../docs/benchmarks/assistant-tools/2026-12-24-gemma-4-e2b.json")),
            ("gemma-4-e4b", include_str!("../../docs/benchmarks/assistant-tools/2026-12-24-gemma-4-e4b.json")),
            ("gemma-4-12b", include_str!("../../docs/benchmarks/assistant-tools/2026-12-24-gemma-4-12b.json")),
            ("gemma-4-26b-a4b", include_str!("../../docs/benchmarks/assistant-tools/2026-12-24-gemma-4-26b-a4b.json")),
            ("inkling-2-mini", include_str!("../../docs/benchmarks/assistant-tools/2026-12-24-inkling-2-mini.json")),
        ];
        assert_eq!(TOOLS_VERIFIED_MODELS, &reports.map(|(id,_)|id));
        for (id, text) in reports {
        let report: serde_json::Value = serde_json::from_str(text).unwrap();
        let model = model_by_id(id).unwrap();
        assert_eq!(report["qualified"], true);
        // Voice thinks only when the model needs it (that is the app's default and its rule); a
        // model that needs thinking must have been qualified with Chat thinking as well.
        assert_eq!(report["thinking"]["voice"], model.tools_need_thinking, "{id}");
        if model.tools_need_thinking {
            assert_eq!(report["thinking"]["chat"], true, "{id}");
        }
        assert_eq!(report["model_sha256"], model.weights.sha256);
        assert_eq!(report["model_revision"], model.revision);
        assert_eq!(report["server_build"], BACKEND_VERSION);
        assert_eq!(report["tools_sha256"], format!("{:x}",Sha256::digest(crate::assistant_tools::definitions().to_string().as_bytes())));
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../tests-data/tools/model-cases.json")).unwrap();
        assert_eq!(report["fixture_sha256"], format!("{:x}",Sha256::digest(include_bytes!("../tests-data/tools/model-cases.json"))));
        let time = fixture["policy_time"].as_str().unwrap();
        for (voice, field) in [(false, "chat_prompt_sha256"), (true, "voice_prompt_sha256")] {
            assert_eq!(report[field], format!("{:x}",Sha256::digest(crate::assistant_tool_loop::qualification_system(voice, model.tools_guidance, time).as_bytes())));
            let mut passes = 0;
            for case in fixture["cases"].as_array().unwrap() {
                let records: Vec<_> = report["records"].as_array().unwrap().iter().filter(|r|r["voice"]==voice && r["case"]==case["id"]).collect();
                assert_eq!(records.len(), 3);
                let passed = records.iter().filter(|r|r["passed"]==true).count() >= 2;
                if case["hard"]==true { assert!(passed, "required case {} must pass",case["id"]); }
                passes += usize::from(passed);
            }
            assert!(passes as u64 >= fixture["required_case_passes"].as_u64().unwrap());
        }
        }
    }

    fn is_lower_hex(value: &str, len: usize) -> bool {
        value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    #[test]
    fn assistant_catalogue_memory_estimates_reproduce_the_measurements() {
        // (id, ctx, gpu MiB, host MiB) from llama-server's buffer report, Vulkan on an RTX 5090.
        for (id, ctx, gpu, host) in [
            // Model + KV + compute + the projector's worst case on the GPU.
            ("gemma-4-e2b", 8192, 2804, 1850),
            ("gemma-4-e2b", 32768, 2972, 1875),
            ("gemma-4-e4b", 8192, 3892, 1923),
            ("gemma-4-e4b", 32768, 4300, 1947),
            ("gemma-4-12b", 8192, 7462, 581),
            ("gemma-4-12b", 32768, 7870, 605),
            ("gemma-4-26b-a4b", 8192, 15458, 429),
            ("gemma-4-26b-a4b", 32768, 15962, 453),
            ("inkling-2-mini", 8192, 17753, 508),
            ("inkling-2-mini", 32768, 18593, 580),
        ] {
            let (g, h) = model_by_id(id).unwrap().memory.at(ctx);
            assert!(g.abs_diff(gpu) <= 8 && h.abs_diff(host) <= 8, "{id} at {ctx}: {g}/{h} vs {gpu}/{host}");
        }
        assert!(models().iter().all(|model| model.memory.measured));
        assert_eq!(model_by_id("gemma-4-e4b").unwrap().max_context, 131_072);
    }

    #[test]
    fn assistant_catalogue_lists_tiers_in_stable_order() {
        let ids: Vec<_> = models().iter().map(|model| model.id).collect();
        assert_eq!(ids, ["gemma-4-e2b", "gemma-4-e4b", "gemma-4-12b", "gemma-4-26b-a4b", "inkling-2-mini"]);
        let tiers: Vec<_> = models().iter().map(|model| model.tier).collect();
        assert_eq!(tiers, [ModelTier::Small, ModelTier::Mid, ModelTier::Large, ModelTier::ExtraLarge, ModelTier::ExtraLarge]);
        assert_eq!(serde_json::to_string(&ModelTier::ExtraLarge).unwrap(), "\"extra-large\"");
        // The recommendation walks the list from the end, so it must be sorted by size.
        let at_32k: Vec<_> = models().iter().map(|model| { let (g, h) = model.memory.at(32_768); g + h }).collect();
        assert!(at_32k.windows(2).all(|pair| pair[0] < pair[1]), "{at_32k:?}");
    }

    #[test]
    fn assistant_catalogue_looks_up_by_id() {
        assert_eq!(model_by_id("gemma-4-e4b").unwrap().label, "Gemma 4 E4B");
        assert_eq!(model_by_id("gemma-4-12b").unwrap().tier, ModelTier::Large);
        assert!(model_by_id("gemma-4").is_none());
        assert!(model_by_id("").is_none());
    }

    #[test]
    fn assistant_catalogue_entries_are_pinned() {
        for model in models() {
            assert!(is_lower_hex(model.revision, 40), "{} revision", model.id);
            for file in model.files() {
                assert!(is_lower_hex(file.sha256, 64), "{} {} sha256", model.id, file.file);
                assert!(file.size > 0);
                let url = model.file_url(file);
                assert!(url.contains(model.revision) && !url.contains("/resolve/main/"), "{url}");
            }
            assert!(model.image_token_estimate >= 512);
        }
        for asset in [&BACKEND_WINDOWS_X64, &BACKEND_MACOS_ARM64] {
            assert!(is_lower_hex(asset.sha256, 64), "{}", asset.file);
            assert!(asset.file.contains(BACKEND_VERSION));
        }
    }

    #[test]
    fn assistant_catalogue_download_totals_match_the_plan() {
        assert_eq!(model_by_id("gemma-4-e2b").unwrap().download_bytes(), 4_170_150_816);
        assert_eq!(model_by_id("gemma-4-e4b").unwrap().download_bytes(), 5_206_068_448);
        assert_eq!(model_by_id("gemma-4-12b").unwrap().download_bytes(), 6_891_472_640);
        assert_eq!(model_by_id("gemma-4-26b-a4b").unwrap().download_bytes(), 15_442_105_888);
        assert_eq!(model_by_id("inkling-2-mini").unwrap().download_bytes(), 18_269_108_896);
    }

    #[test]
    fn assistant_catalogue_model_urls_use_the_pinned_revision() {
        let model = model_by_id("gemma-4-e2b").unwrap();
        assert_eq!(
            model.file_url(&model.weights),
            "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/0314792d7f1f7e229411f620751375812bb9faf2/gemma-4-E2B-it-UD-Q4_K_XL.gguf"
        );
    }

    #[test]
    fn assistant_catalogue_backend_asset_by_platform() {
        assert_eq!(
            backend_asset_for("windows", "x86_64").unwrap().url(),
            "https://github.com/ggml-org/llama.cpp/releases/download/b13368/llama-b13368-bin-win-vulkan-x64.zip"
        );
        assert_eq!(backend_asset_for("macos", "aarch64").unwrap().size, 17_629_551);
        assert!(backend_asset_for("macos", "x86_64").is_none());
        assert!(backend_asset_for("windows", "aarch64").is_none());
        assert!(backend_asset_for("linux", "x86_64").is_none());
    }
}
