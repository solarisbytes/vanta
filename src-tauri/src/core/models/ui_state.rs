use serde::{Deserialize, Serialize};

/// Class-D device-local UI preferences (merged, debounced, non-critical).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiState {
    #[serde(default = "default_theme")]
    pub theme: String, // "system" | "light" | "dark"
    #[serde(default = "default_language")]
    pub language: String, // "system" | "zh-CN" | "en-US"
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default = "default_page")]
    pub active_page: String,
    #[serde(default)]
    pub onboarding_completed: bool,
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_language() -> String {
    "system".to_string()
}

fn default_page() -> String {
    "dashboard".to_string()
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            language: default_language(),
            sidebar_collapsed: false,
            active_page: default_page(),
            onboarding_completed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiStatePatch {
    pub theme: Option<String>,
    pub language: Option<String>,
    pub sidebar_collapsed: Option<bool>,
    pub active_page: Option<String>,
    pub onboarding_completed: Option<bool>,
}

fn is_valid_theme(value: &str) -> bool {
    matches!(value, "system" | "light" | "dark")
}

fn is_valid_language(value: &str) -> bool {
    matches!(value, "system" | "zh-CN" | "en-US")
}

fn is_valid_page(value: &str) -> bool {
    matches!(
        value,
        "dashboard"
            | "proxies"
            | "policies"
            | "profiles"
            | "connections"
            | "traffic"
            | "rules"
            | "logs"
            | "settings"
    )
}

impl UiState {
    /// Clamp values loaded from disk to the known enums so a hand-edited/corrupt
    /// `ui-state.json` cannot inject unexpected strings into the UI init script.
    pub fn sanitized(mut self) -> Self {
        if !is_valid_theme(&self.theme) {
            self.theme = default_theme();
        }
        if !is_valid_language(&self.language) {
            self.language = default_language();
        }
        if !is_valid_page(&self.active_page) {
            self.active_page = default_page();
        }
        self
    }

    pub fn apply_patch(&mut self, patch: &UiStatePatch) {
        if let Some(ref theme) = patch.theme {
            if is_valid_theme(theme) {
                self.theme = theme.clone();
            }
        }
        if let Some(ref language) = patch.language {
            if is_valid_language(language) {
                self.language = language.clone();
            }
        }
        if let Some(collapsed) = patch.sidebar_collapsed {
            self.sidebar_collapsed = collapsed;
        }
        if let Some(ref page) = patch.active_page {
            if is_valid_page(page) {
                self.active_page = page.clone();
            }
        }
        if let Some(completed) = patch.onboarding_completed {
            self.onboarding_completed = completed;
        }
    }
}
