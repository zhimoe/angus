//! Built-in service presets and unified offline/online model catalog
//! (Model Spec vs Wire Compat, aligned with Mote and Niya).

use crate::config::ProviderKind;
use angus_wire::WireCompat;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Upstream open model registry used for online catalog refreshes (Pi / OpenCode style).
pub const DEFAULT_MODELS_DEV_URL: &str = "https://models.dev/api.json";

const EMBEDDED_CATALOG_JSON: &str = include_str!("models_catalog.json");

#[derive(Clone, Copy, Debug)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: ProviderKind,
    pub base_url: &'static str,
    pub api_key_env: Option<&'static str>,
    pub default_model: &'static str,
    pub models: &'static [&'static str],
    pub context_window: Option<u32>,
}

pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "deepseek",
        label: "DeepSeek (default)",
        kind: ProviderKind::OpenAiChat,
        base_url: "https://api.deepseek.com/v1",
        api_key_env: Some("DEEPSEEK_API_KEY"),
        default_model: "deepseek-flash",
        models: &["deepseek-flash", "deepseek-v4-pro"],
        context_window: Some(1_048_576),
    },
    ProviderPreset {
        id: "openai",
        label: "OpenAI",
        kind: ProviderKind::OpenAiChat,
        base_url: "https://api.openai.com/v1",
        api_key_env: Some("OPENAI_API_KEY"),
        default_model: "gpt-6.3-astra",
        models: &[
            "gpt-6.3-astra",
            "gpt-6.2-sol",
            "gpt-6.1-terra",
            "gpt-6-luna",
        ],
        context_window: Some(1_050_000),
    },
    ProviderPreset {
        id: "gemini",
        label: "Google Gemini API",
        kind: ProviderKind::Gemini,
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        api_key_env: Some("GEMINI_API_KEY"),
        default_model: "gemini-4-neon",
        // Use the adapter's full catalog, including pricing and limits.
        models: &[],
        context_window: Some(1_048_576),
    },
    ProviderPreset {
        id: "anthropic",
        label: "Anthropic (Messages API)",
        kind: ProviderKind::Anthropic,
        base_url: "https://api.anthropic.com",
        api_key_env: Some("ANTHROPIC_API_KEY"),
        default_model: "claude-opus-5-5",
        models: &[],
        context_window: None,
    },
    ProviderPreset {
        id: "qwen",
        label: "Qwen (DashScope)",
        kind: ProviderKind::OpenAiChat,
        base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        api_key_env: Some("DASHSCOPE_API_KEY"),
        default_model: "qwen3-coder-plus",
        models: &[
            "qwen3-coder-plus",
            "qwen3.5-plus",
            "qwen3-max",
            "qwen-vl-max",
            "qwen-plus",
            "qwen-turbo",
        ],
        context_window: Some(1_000_000),
    },
];

pub const PRIMARY_LOGIN_PRESET_IDS: &[&str] = &["deepseek", "openai", "gemini", "anthropic"];

pub fn preset(id: &str) -> Option<&'static ProviderPreset> {
    PRESETS.iter().find(|p| p.id == id)
}

pub fn primary_login_presets() -> Vec<&'static ProviderPreset> {
    PRIMARY_LOGIN_PRESET_IDS
        .iter()
        .filter_map(|id| preset(id))
        .collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CatalogLimits {
    #[serde(default)]
    pub context: u32,
    #[serde(default)]
    pub output: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CatalogCost {
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CatalogCapabilities {
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub temperature: bool,
    #[serde(default)]
    pub structured_output: bool,
}

impl CatalogCapabilities {
    pub fn has_vision(&self) -> bool {
        self.inputs.iter().any(|m| m.eq_ignore_ascii_case("image"))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CatalogModelSpec {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub limits: CatalogLimits,
    #[serde(default)]
    pub cost: CatalogCost,
    #[serde(default)]
    pub capabilities: CatalogCapabilities,
    #[serde(default)]
    pub compat: Option<WireCompat>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CatalogProvider {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub env_vars: Vec<String>,
    #[serde(default)]
    pub default_model: String,
    #[serde(default)]
    pub compat: WireCompat,
    #[serde(default)]
    pub models: Vec<CatalogModelSpec>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModelCatalog {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub providers: HashMap<String, CatalogProvider>,
}

static EMBEDDED_CATALOG: OnceLock<ModelCatalog> = OnceLock::new();

pub fn embedded_catalog() -> &'static ModelCatalog {
    EMBEDDED_CATALOG.get_or_init(|| serde_json::from_str(EMBEDDED_CATALOG_JSON).unwrap_or_default())
}

pub fn catalog_cache_path() -> Option<PathBuf> {
    crate::config::user_config_path(None)
        .parent()
        .map(|d| d.join("models-catalog.json"))
}

fn canonical_provider_key(provider: &str) -> String {
    match provider.trim().to_ascii_lowercase().as_str() {
        "openai_chat" | "openai_responses" | "responses" => "openai".into(),
        "google" => "gemini".into(),
        "dashscope" | "alibaba" | "alibaba-cn" => "qwen".into(),
        other => other.into(),
    }
}

fn normalize_model_lookup_id(model: &str) -> String {
    let mut m = model.trim().to_ascii_lowercase();
    if let Some((before, _)) = m.split_once('[') {
        m = before.trim().to_string();
    }
    if let Some((_, after)) = m.split_once('/')
        && !after.is_empty()
    {
        m = after.trim().to_string();
    }
    m
}

fn merge_catalog_into(base: &mut ModelCatalog, overlay: ModelCatalog) {
    for (raw_pid, oprov) in overlay.providers {
        let key = canonical_provider_key(&raw_pid);
        let Some(bprov) = base.providers.get_mut(&key) else {
            base.providers.insert(key, oprov);
            continue;
        };
        if bprov.name.is_empty() {
            bprov.name = oprov.name;
        }
        if bprov.api.is_empty() {
            bprov.api = oprov.api;
        }
        if bprov.base_url.is_empty() {
            bprov.base_url = oprov.base_url;
        }
        if bprov.default_model.is_empty() {
            bprov.default_model = oprov.default_model;
        }
        for om in oprov.models {
            let low = om.id.to_ascii_lowercase();
            if let Some(cur) = bprov
                .models
                .iter_mut()
                .find(|m| m.id.to_ascii_lowercase() == low)
            {
                if om.limits.context > 0 {
                    cur.limits.context = om.limits.context;
                }
                if om.limits.output > 0 {
                    cur.limits.output = om.limits.output;
                }
                if om.cost.input > 0.0 || om.cost.output > 0.0 {
                    cur.cost = om.cost;
                }
                if !om.capabilities.inputs.is_empty() {
                    cur.capabilities.inputs = om.capabilities.inputs;
                }
                if !om.capabilities.efforts.is_empty() {
                    cur.capabilities.efforts = om.capabilities.efforts;
                }
            } else {
                bprov.models.push(om);
            }
        }
    }
    if !overlay.updated_at.is_empty() {
        base.updated_at = overlay.updated_at;
    }
}

pub fn load_catalog_with_cache(cache_path: Option<&Path>) -> ModelCatalog {
    let mut merged = embedded_catalog().clone();
    if let Some(path) = cache_path
        && let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(overlay) = serde_json::from_str::<ModelCatalog>(&raw)
    {
        merge_catalog_into(&mut merged, overlay);
    }
    merged
}

fn match_model_in_provider(
    prov: &CatalogProvider,
    norm_model: &str,
) -> Option<(CatalogModelSpec, WireCompat)> {
    for m in &prov.models {
        if m.id.eq_ignore_ascii_case(norm_model) {
            let compat = m.compat.clone().unwrap_or_else(|| prov.compat.clone());
            return Some((m.clone(), compat));
        }
    }
    let mut best: Option<&CatalogModelSpec> = None;
    for m in &prov.models {
        let id = m.id.to_ascii_lowercase();
        if norm_model.starts_with(&id) {
            let rest = &norm_model[id.len()..];
            if (rest.is_empty()
                || rest.starts_with('-')
                || rest.starts_with(':')
                || rest.starts_with('@'))
                && best.is_none_or(|b| id.len() > b.id.len())
            {
                best = Some(m);
            }
        }
    }
    best.map(|m| {
        let compat = m.compat.clone().unwrap_or_else(|| prov.compat.clone());
        (m.clone(), compat)
    })
}

/// Resolve per-model capabilities, limits, pricing, and wire-compat from the
/// merged catalog (cached `models.dev` overlay on top of embedded offline catalog).
pub fn lookup_model_spec(provider: &str, model: &str) -> Option<(CatalogModelSpec, WireCompat)> {
    let cache = catalog_cache_path();
    let cat = load_catalog_with_cache(cache.as_deref());
    lookup_model_spec_in(&cat, provider, model)
}

pub fn lookup_model_spec_in(
    cat: &ModelCatalog,
    provider: &str,
    model: &str,
) -> Option<(CatalogModelSpec, WireCompat)> {
    let norm = normalize_model_lookup_id(model);
    if norm.is_empty() {
        return None;
    }
    let key = canonical_provider_key(provider);
    if !key.is_empty()
        && let Some(prov) = cat.providers.get(&key)
        && let Some(hit) = match_model_in_provider(prov, &norm)
    {
        return Some(hit);
    }
    for pid in ["deepseek", "openai", "anthropic", "qwen", "gemini"] {
        if let Some(prov) = cat.providers.get(pid)
            && let Some(hit) = match_model_in_provider(prov, &norm)
        {
            return Some(hit);
        }
    }
    for prov in cat.providers.values() {
        if let Some(hit) = match_model_in_provider(prov, &norm) {
            return Some(hit);
        }
    }
    None
}

/// Parse an upstream `models.dev/api.json` payload into the unified `ModelCatalog`.
pub fn parse_models_dev_catalog(raw: &str) -> Result<(ModelCatalog, usize), String> {
    let root: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("decode models.dev catalog: {e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("models.dev catalog root must be a JSON object".into());
    };
    let mut cat = ModelCatalog {
        schema_version: 1,
        source: "models.dev".into(),
        updated_at: chrono_like_unix_secs(),
        providers: HashMap::new(),
    };
    let mut count = 0usize;
    for (raw_pid, pval) in obj {
        let Some(pobj) = pval.as_object() else {
            continue;
        };
        let Some(models_obj) = pobj.get("models").and_then(|v| v.as_object()) else {
            continue;
        };
        let pid = canonical_provider_key(raw_pid);
        if pid.is_empty() || models_obj.is_empty() {
            continue;
        }
        let prov = cat.providers.entry(pid.clone()).or_default();
        if prov.name.is_empty() {
            prov.name = pobj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(&pid)
                .to_string();
        }
        if prov.base_url.is_empty() {
            prov.base_url = pobj
                .get("api")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
        for (mid, mval) in models_obj {
            let Some(mobj) = mval.as_object() else {
                continue;
            };
            let id = mobj
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(mid)
                .trim()
                .to_string();
            if id.is_empty() {
                continue;
            }
            let inputs: Vec<String> = mobj
                .get("modalities")
                .and_then(|v| v.get("input"))
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec!["text".into()]);
            let limit = mobj.get("limit");
            let cost = mobj.get("cost");
            prov.models.push(CatalogModelSpec {
                id: id.clone(),
                name: mobj
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&id)
                    .to_string(),
                limits: CatalogLimits {
                    context: limit
                        .and_then(|l| l.get("context"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32,
                    output: limit
                        .and_then(|l| l.get("output"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32,
                },
                cost: CatalogCost {
                    input: cost
                        .and_then(|c| c.get("input"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    output: cost
                        .and_then(|c| c.get("output"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    cache_read: cost
                        .and_then(|c| c.get("cache_read"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    cache_write: cost
                        .and_then(|c| c.get("cache_write"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                },
                capabilities: CatalogCapabilities {
                    inputs,
                    tools: mobj
                        .get("tool_call")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    reasoning: mobj
                        .get("reasoning")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    efforts: Vec::new(),
                    temperature: mobj
                        .get("temperature")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    structured_output: matches!(pid.as_str(), "openai" | "gemini" | "qwen"),
                },
                compat: None,
            });
            count += 1;
        }
    }
    Ok((cat, count))
}

fn chrono_like_unix_secs() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{secs}")
}

/// Fetch upstream `models.dev` catalog asynchronously, merge over the embedded
/// offline curated catalog, and persist atomically to `cache_path`.
pub async fn refresh_catalog_from_models_dev(
    source_url: Option<&str>,
    cache_path: &Path,
) -> Result<usize, String> {
    let url = source_url.unwrap_or(DEFAULT_MODELS_DEV_URL);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let resp = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| format!("fetch {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("fetch {url}: HTTP {}", resp.status()));
    }
    let body = resp.text().await.map_err(|e| format!("read {url}: {e}"))?;
    let (parsed, count) = parse_models_dev_catalog(&body)?;
    let mut merged = embedded_catalog().clone();
    merge_catalog_into(&mut merged, parsed);
    merged.source = "offline-curated+models.dev".into();
    let encoded = serde_json::to_string_pretty(&merged).map_err(|e| e.to_string())?;
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = cache_path.with_extension("json.tmp");
    std::fs::write(&tmp, encoded).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, cache_path).map_err(|e| e.to_string())?;
    Ok(count)
}

/// Validate explicit required parameters when adding a custom provider.
pub fn validate_custom_provider_params(
    id: &str,
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
    allow_keyless: bool,
) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("provider id is required".into());
    }
    endpoint(base_url)?;
    if model.trim().is_empty() {
        return Err("model id is required".into());
    }
    let has_key = api_key.is_some_and(|k| !k.trim().is_empty());
    if !has_key && !allow_keyless && !is_local(base_url) {
        return Err(format!(
            "API key is required for remote custom provider `{id}` (only localhost endpoints may omit API key)"
        ));
    }
    Ok(())
}

pub fn endpoint(raw: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(raw).map_err(|_| "invalid provider URL")?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("expected an HTTP(S) base URL without credentials, query or fragment".into());
    }
    Ok(url)
}

pub fn is_local(raw: &str) -> bool {
    endpoint(raw).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_presets_point_at_current_models() {
        let deepseek = preset("deepseek").unwrap();
        assert_eq!(deepseek.default_model, "deepseek-flash");
        assert!(deepseek.models.contains(&"deepseek-flash"));
        assert!(!deepseek.models.contains(&"deepseek-chat"));
        assert_eq!(preset("openai").unwrap().default_model, "gpt-6.3-astra");
        assert_eq!(preset("gemini").unwrap().default_model, "gemini-4-neon");
        assert_eq!(preset("qwen").unwrap().default_model, "qwen3-coder-plus");
    }

    #[test]
    fn offline_catalog_covers_openai_claude_deepseek_qwen() {
        let cat = embedded_catalog();
        for (prov, model, want_vision, want_reasoning) in [
            ("deepseek", "deepseek-flash", true, true),
            ("deepseek", "deepseek-v4-pro", true, true),
            ("deepseek", "deepseek-chat", false, false),
            ("openai", "gpt-6.3-astra", true, true),
            ("anthropic", "claude-opus-5-5", true, true),
            ("qwen", "qwen3-coder-plus", false, true),
            ("qwen", "qwen3.5-plus", true, true),
            ("qwen", "qwen-vl-max", true, false),
        ] {
            let (spec, compat) = lookup_model_spec_in(cat, prov, model)
                .unwrap_or_else(|| panic!("missing {prov}/{model}"));
            assert_eq!(
                spec.capabilities.has_vision(),
                want_vision,
                "{prov}/{model}"
            );
            assert_eq!(
                spec.capabilities.reasoning, want_reasoning,
                "{prov}/{model}"
            );
            assert!(!compat.max_tokens_field.is_empty(), "{prov}/{model}");
        }
    }

    #[test]
    fn parse_models_dev_merges_over_curated_offline_catalog() {
        let sample = r#"{
            "qwen": {
                "name": "Qwen",
                "api": "https://dashscope.aliyuncs.com/compatible-mode/v1",
                "models": {
                    "qwen3-next-online": {
                        "id": "qwen3-next-online",
                        "name": "Qwen3 Next Online",
                        "reasoning": true,
                        "tool_call": true,
                        "modalities": { "input": ["text", "image"] },
                        "limit": { "context": 524288, "output": 32768 },
                        "cost": { "input": 0.4, "output": 1.2, "cache_read": 0.08 }
                    }
                }
            }
        }"#;
        let (parsed, count) = parse_models_dev_catalog(sample).unwrap();
        assert_eq!(count, 1);
        let mut merged = embedded_catalog().clone();
        merge_catalog_into(&mut merged, parsed);
        let (spec, _) = lookup_model_spec_in(&merged, "qwen", "qwen3-next-online").unwrap();
        assert!(spec.capabilities.has_vision());
        assert_eq!(spec.limits.context, 524_288);
        assert!(lookup_model_spec_in(&merged, "deepseek", "deepseek-flash").is_some());
    }

    #[test]
    fn custom_provider_validation_enforces_required_params() {
        assert!(
            validate_custom_provider_params(
                "proxy",
                "https://api.example.com/v1",
                "m",
                None,
                false
            )
            .is_err()
        );
        assert!(
            validate_custom_provider_params(
                "local",
                "http://127.0.0.1:8000/v1",
                "qwen3-coder-plus",
                None,
                false
            )
            .is_ok()
        );
        assert!(
            validate_custom_provider_params(
                "proxy",
                "https://api.example.com/v1",
                "qwen3-coder-plus",
                Some("sk-test"),
                false
            )
            .is_ok()
        );
    }
}
