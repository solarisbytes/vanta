use crate::core::models::{Diagnostic, DiagnosticOwner, DiagnosticSeverity, LocalizedDiagnostic};
use crate::t;
use std::collections::BTreeMap;

pub const REMOTE_SCHEMA_UNSUPPORTED: &str = "remote-schema-unsupported";
pub const REMOTE_LIMIT_EXCEEDED: &str = "remote-limit-exceeded";
pub const REMOTE_FETCH_FAILED: &str = "remote-fetch-failed";
pub const REMOTE_SHA_MISMATCH: &str = "remote-sha-mismatch";
pub const REMOTE_BEHAVIOR_MISMATCH: &str = "remote-behavior-mismatch";
pub const REMOTE_UNBOUND_SLOT: &str = "remote-unbound-slot";
pub const REMOTE_DANGLING_TARGET: &str = "remote-dangling-target";
pub const REMOTE_SHADOWED: &str = "remote-shadowed";
pub const REMOTE_STALE: &str = "remote-stale";
pub const REMOTE_SNAPSHOT_MISSING: &str = "remote-snapshot-missing";
pub const REMOTE_PROVIDER_NAME_COLLISION: &str = "remote-provider-name-collision";
pub const REMOTE_UNSUPPORTED_RULE_TYPE: &str = "remote-unsupported-rule-type";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceIssue {
    pub code: &'static str,
    pub params: BTreeMap<String, String>,
}

impl SourceIssue {
    pub fn new(code: &'static str, pairs: &[(&str, String)]) -> Self {
        let mut params = BTreeMap::new();
        for (key, value) in pairs {
            params.insert((*key).to_string(), value.clone());
        }
        Self { code, params }
    }

    pub fn detail(code: &'static str, detail: impl Into<String>) -> Self {
        Self::new(code, &[("detail", detail.into())])
    }

    pub fn message(&self) -> String {
        message_for(self.code, &self.params)
    }
}

pub fn is_remote_code(code: &str) -> bool {
    code.starts_with("remote-")
}

fn param<'a>(params: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    params.get(key).map(String::as_str).unwrap_or("")
}

pub fn message_for(code: &str, params: &BTreeMap<String, String>) -> String {
    match code {
        REMOTE_SCHEMA_UNSUPPORTED => t!(
            "remote.diagnostics.schemaUnsupported",
            detail = param(params, "detail")
        ),
        REMOTE_LIMIT_EXCEEDED => t!(
            "remote.diagnostics.limitExceeded",
            detail = param(params, "detail")
        ),
        REMOTE_FETCH_FAILED => t!(
            "remote.diagnostics.fetchFailed",
            detail = param(params, "detail")
        ),
        REMOTE_SHA_MISMATCH => t!(
            "remote.diagnostics.shaMismatch",
            setId = param(params, "setId")
        ),
        REMOTE_BEHAVIOR_MISMATCH => t!(
            "remote.diagnostics.behaviorMismatch",
            setId = param(params, "setId")
        ),
        REMOTE_UNBOUND_SLOT => t!(
            "remote.diagnostics.unboundSlot",
            slots = param(params, "slots")
        ),
        REMOTE_DANGLING_TARGET => t!(
            "remote.diagnostics.danglingTarget",
            target = param(params, "target")
        ),
        REMOTE_SHADOWED => t!(
            "remote.diagnostics.shadowed",
            setId = param(params, "setId")
        ),
        REMOTE_STALE => t!("remote.diagnostics.stale", name = param(params, "name")),
        REMOTE_SNAPSHOT_MISSING => t!(
            "remote.diagnostics.snapshotMissing",
            setId = param(params, "setId")
        ),
        REMOTE_PROVIDER_NAME_COLLISION => t!(
            "remote.diagnostics.providerNameCollision",
            name = param(params, "name")
        ),
        REMOTE_UNSUPPORTED_RULE_TYPE => t!(
            "remote.diagnostics.unsupportedRuleType",
            ruleType = param(params, "ruleType")
        ),
        other => t!("remote.diagnostics.unknown", code = other),
    }
}

pub fn owner_source(id: &str) -> DiagnosticOwner {
    DiagnosticOwner {
        kind: "remoteSource".to_string(),
        id: id.to_string(),
    }
}

pub fn owner_set(source_id: &str, set_id: &str) -> DiagnosticOwner {
    DiagnosticOwner {
        kind: "remoteSet".to_string(),
        id: format!("{source_id}/{set_id}"),
    }
}

pub fn error(issue: &SourceIssue, owner: DiagnosticOwner) -> Diagnostic {
    Diagnostic {
        severity: DiagnosticSeverity::Error,
        code: issue.code.to_string(),
        owner,
        field: None,
        params: issue.params.clone(),
    }
}

pub fn warning(
    code: &'static str,
    owner: DiagnosticOwner,
    params: BTreeMap<String, String>,
) -> Diagnostic {
    Diagnostic {
        severity: DiagnosticSeverity::Warning,
        code: code.to_string(),
        owner,
        field: None,
        params,
    }
}

pub fn localize(diag: &Diagnostic) -> LocalizedDiagnostic {
    LocalizedDiagnostic {
        code: diag.code.clone(),
        severity: diag.severity,
        owner: diag.owner.clone(),
        field: diag.field.clone(),
        params: diag.params.clone(),
        message: message_for(&diag.code, &diag.params),
    }
}

pub fn localize_all(diags: &[Diagnostic]) -> Vec<LocalizedDiagnostic> {
    diags.iter().map(localize).collect()
}
