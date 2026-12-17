//! Model identifiers come from the selected CLI profile.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    #[serde(skip)]
    pub efforts: Vec<String>,
    #[serde(skip)]
    pub default_effort: Option<String>,
    #[serde(skip)]
    pub current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    #[serde(skip)]
    pub variant: Option<(String, String)>,
    pub id: String,
    pub name: String,
}

pub fn list(items: &Value, id_key: &str, name_key: &str) -> Vec<Model> {
    let mut models = Vec::new();
    for item in items.as_array().into_iter().flatten() {
        let Some(id) = item[id_key].as_str() else {
            continue;
        };
        if id.is_empty()
            || id.len() > 256
            || id.chars().any(char::is_control)
            || item["hidden"] == true
            || models.iter().any(|m: &Model| m.id == id)
        {
            continue;
        }
        let name = item[name_key]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(id);
        let mut efforts = Vec::new();
        let levels = match id_key {
            "model" => item["supportedReasoningEfforts"].as_array(),
            "value" if item["supportsEffort"] != false => item["supportedEffortLevels"].as_array(),
            _ => None,
        };
        for level in levels.into_iter().flatten().take(64) {
            if let Some(v) = level.as_str().or_else(|| level["reasoningEffort"].as_str())
                && valid_level(v)
                && !efforts.iter().any(|x| x == v)
            {
                efforts.push(v.to_owned());
            }
        }
        order_efforts(&mut efforts);
        models.push(Model {
            efforts,
            default_effort: item["defaultReasoningEffort"].as_str().map(str::to_owned),
            current: id_key == "value" && id == "default",
            family_name: None,
            variant: None,
            id: id.into(),
            name: super::activity::short(name),
        });
        if models.len() == 512 {
            break;
        }
    }
    models
}

fn valid_level(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 48
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// Some ACP catalogs list variants alphabetically (high before low). Keep a
// provider's order when its scale includes a level whose meaning we don't know.
fn order_efforts(levels: &mut [String]) {
    const SCALE: &[&str] = &[
        "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
    ];
    let rank = |level: &String| SCALE.iter().position(|&id| id == level);
    if levels.iter().all(|level| rank(level).is_some()) {
        levels.sort_by_key(rank);
    }
}

pub fn effort_label(id: &str) -> &str {
    match id {
        "none" => "Nenhum",
        "minimal" => "Mínimo",
        "low" => "Baixo",
        "medium" => "Médio",
        "high" => "Alto",
        "xhigh" => "Extra alto",
        "max" => "Máximo",
        "ultra" => "Ultra",
        other => other,
    }
}

/// Match native ACP variants against the model families exposed by this CLI.
/// Keep the original wire IDs for selection. A family with no variants has no effort picker.
pub fn acp(session: &Value) -> Vec<Model> {
    let source = &session["models"];
    let mut models = list(&source["availableModels"], "modelId", "name");
    let families = session["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["category"] == "model" && o["type"] == "select")
        .and_then(|o| o["options"].as_array());
    let levels = session["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["category"] == "thought_level" && o["type"] == "select")
        .and_then(|o| o["options"].as_array());
    for m in &mut models {
        m.current = source["currentModelId"] == m.id.as_str();
        if let Some((base, level)) = m.id.rsplit_once('-')
            && (effort_label(level) != level
                || levels.into_iter().flatten().any(|o| o["value"] == level))
            && valid_level(level)
            && let Some(family) = families.into_iter().flatten().find(|o| o["value"] == base)
        {
            m.variant = Some((base.into(), level.into()));
            m.family_name = family["name"].as_str().map(super::activity::short);
        }
    }
    let mut groups: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (base, level) in models.iter().filter_map(|m| m.variant.as_ref()) {
        groups.entry(base.clone()).or_default().push(level.clone());
    }
    for levels in groups.values_mut() {
        order_efforts(levels);
    }
    for m in &mut models {
        if let Some((base, _)) = &m.variant {
            m.efforts.clone_from(&groups[base]);
        }
    }
    models
}

/// ACP v1 model options may be grouped by provider or listed directly.
pub(super) fn acp_model_config(session: &Value) -> Option<(&str, &str, Vec<Model>)> {
    let option = session["configOptions"]
        .as_array()?
        .iter()
        .find(|o| o["category"] == "model" && o["type"] == "select")?;
    let valid = |s: &&str| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control);
    let key = option["id"].as_str().filter(valid)?;
    let current = option["currentValue"].as_str().filter(valid)?;
    let mut flat = Vec::new();
    for entry in option["options"].as_array()? {
        if let Some(group) = entry["options"].as_array() {
            flat.extend(group.iter().take(512 - flat.len()).cloned());
        } else {
            flat.push(entry.clone());
        }
        if flat.len() >= 512 {
            break;
        }
    }
    let mut models = list(&Value::Array(flat), "value", "name");
    for model in &mut models {
        model.current = model.id == current;
    }
    Some((key, current, models))
}

/// Claude and ACP acknowledge a model change before receiving the queued prompt.
#[derive(Default)]
pub(super) struct Change {
    pub applied: Option<String>,
    pending: Option<(Option<String>, Value)>,
}
impl Change {
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    pub fn request(&mut self, model: Option<&str>, prompt: Value, control: Value) -> Value {
        self.pending = Some((model.map(str::to_owned), prompt));
        control
    }
    pub fn confirm(&mut self) -> Option<Value> {
        let (model, prompt) = self.pending.take()?;
        self.applied = model;
        Some(prompt)
    }
}
