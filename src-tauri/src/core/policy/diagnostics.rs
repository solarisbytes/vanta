use crate::core::models::{Diagnostic, DiagnosticOwner, DiagnosticSeverity, LocalizedDiagnostic};
use crate::t;
use std::collections::BTreeMap;

pub const ENTITY_ID_INVALID: &str = "entity-id-invalid";
pub const ENTITY_ID_DUPLICATE: &str = "entity-id-duplicate";
pub const POLICY_NAME_EMPTY: &str = "policy-name-empty";
pub const POLICY_NAME_INVALID: &str = "policy-name-invalid";
pub const POLICY_NAME_DUPLICATE: &str = "policy-name-duplicate";
pub const POLICY_NAME_COLLISION: &str = "policy-name-collision";
pub const POLICY_NAME_NODE_COLLISION: &str = "policy-name-node-collision";
pub const MANUAL_EGRESS_EMPTY: &str = "manual-egress-empty";
pub const FILTER_EGRESS_EMPTY: &str = "filter-egress-empty";
pub const NODE_REF_MISSING: &str = "node-ref-missing";
pub const SCHEDULER_PARAMS_INVALID: &str = "scheduler-params-invalid";
pub const CUSTOM_REGEX_INVALID: &str = "custom-regex-invalid";
pub const ALIAS_TARGET_MISSING: &str = "alias-target-missing";
pub const ALIAS_CONFLICT: &str = "alias-conflict";
pub const PLACEMENT_PARENT_MISSING: &str = "placement-parent-missing";
pub const PLACEMENT_PARENT_NOT_GROUP: &str = "placement-parent-not-group";
pub const PLACEMENT_PARENT_SELF: &str = "placement-parent-self";
pub const PLACEMENT_DUPLICATE_MEMBER: &str = "placement-duplicate-member";
pub const POLICY_CYCLE: &str = "policy-cycle";
pub const RULE_TARGET_MISSING: &str = "rule-target-missing";
pub const RULE_CONDITION_INVALID: &str = "rule-condition-invalid";
pub const RULE_MATCH_NOT_LAST: &str = "rule-match-not-last";
pub const POLICY_UNUSED: &str = "policy-unused";
pub const POLICY_DISABLED_REFERENCED: &str = "policy-disabled-referenced";
pub const SOURCE_DIALER_PROXY_MISSING: &str = "source-dialer-proxy-missing";
pub const SOURCE_DIALER_PROXY_OVERWRITTEN: &str = "source-dialer-proxy-overwritten";
pub const SOURCE_DIALER_PROXY_CYCLE: &str = "source-dialer-proxy-cycle";

pub const MIGRATION_REGEX_FALLBACK: &str = "migration-regex-fallback";
pub const MIGRATION_EXCLUDE_INFO_MERGED: &str = "migration-exclude-info-merged";
pub const MIGRATION_UNKNOWN_GROUP_TYPE: &str = "migration-unknown-group-type";
pub const MIGRATION_NAME_RENAMED: &str = "migration-name-renamed";
pub const MIGRATION_REPLACES_TRUNCATED: &str = "migration-replaces-truncated";
pub const MIGRATION_PLACEMENT_DROPPED: &str = "migration-placement-dropped";
pub const MIGRATION_RULE_TARGET_DEGRADED: &str = "migration-rule-target-degraded";
pub const MIGRATION_ID_REGENERATED: &str = "migration-id-regenerated";

pub fn policy_owner(id: &str) -> DiagnosticOwner {
    DiagnosticOwner {
        kind: "policy".to_string(),
        id: id.to_string(),
    }
}

pub fn rule_owner(id: &str) -> DiagnosticOwner {
    DiagnosticOwner {
        kind: "rule".to_string(),
        id: id.to_string(),
    }
}

pub fn source_owner(profile_id: &str) -> DiagnosticOwner {
    DiagnosticOwner {
        kind: "source".to_string(),
        id: profile_id.to_string(),
    }
}

pub fn params(pairs: &[(&str, String)]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for (k, v) in pairs {
        map.insert((*k).to_string(), v.clone());
    }
    map
}

pub fn make_diagnostic(
    severity: DiagnosticSeverity,
    code: &'static str,
    owner: DiagnosticOwner,
    field: Option<&str>,
    params: BTreeMap<String, String>,
) -> Diagnostic {
    Diagnostic {
        severity,
        code: code.to_string(),
        owner,
        field: field.map(str::to_string),
        params,
    }
}

pub fn error(
    code: &'static str,
    owner: DiagnosticOwner,
    field: Option<&str>,
    params: BTreeMap<String, String>,
) -> Diagnostic {
    make_diagnostic(DiagnosticSeverity::Error, code, owner, field, params)
}

pub fn warning(
    code: &'static str,
    owner: DiagnosticOwner,
    field: Option<&str>,
    params: BTreeMap<String, String>,
) -> Diagnostic {
    make_diagnostic(DiagnosticSeverity::Warning, code, owner, field, params)
}

fn param<'a>(diag: &'a Diagnostic, key: &str) -> &'a str {
    diag.params.get(key).map(String::as_str).unwrap_or("")
}

pub fn format_diagnostic_message(diag: &Diagnostic) -> String {
    match diag.code.as_str() {
        ENTITY_ID_INVALID => t!(
            "policy.diagnostics.invalidIdentifierFormat",
            id = param(diag, "id")
        ),
        ENTITY_ID_DUPLICATE => t!(
            "policy.diagnostics.duplicateIdentifier",
            id = param(diag, "id")
        ),
        POLICY_NAME_EMPTY => t!("policy.diagnostics.policyNameEmpty"),
        POLICY_NAME_INVALID => {
            t!(
                "policy.diagnostics.policyNameInvalid",
                name = param(diag, "name")
            )
        }
        POLICY_NAME_DUPLICATE => t!(
            "policy.diagnostics.duplicatePolicyName",
            name = param(diag, "name")
        ),
        POLICY_NAME_COLLISION => t!(
            "policy.diagnostics.policyNameConflictsGroup",
            name = param(diag, "name")
        ),
        POLICY_NAME_NODE_COLLISION => {
            t!(
                "policy.diagnostics.policyNameConflictsNode",
                name = param(diag, "name")
            )
        }
        MANUAL_EGRESS_EMPTY => t!("policy.diagnostics.manualEgressNeedsNode"),
        FILTER_EGRESS_EMPTY => t!("policy.diagnostics.filterEgressNoNodes"),
        NODE_REF_MISSING => t!(
            "policy.diagnostics.referencedNodeMissing",
            name = param(diag, "name")
        ),
        SCHEDULER_PARAMS_INVALID => {
            t!(
                "policy.diagnostics.invalidSchedulerParams",
                reason = param(diag, "reason")
            )
        }
        CUSTOM_REGEX_INVALID => {
            t!(
                "policy.diagnostics.invalidCustomRegex",
                reason = param(diag, "reason")
            )
        }
        ALIAS_TARGET_MISSING => {
            t!(
                "policy.diagnostics.replaceGroupUnavailable",
                target = param(diag, "target")
            )
        }
        ALIAS_CONFLICT => t!(
            "policy.diagnostics.policyDuplicateReplacement",
            target = param(diag, "target")
        ),
        PLACEMENT_PARENT_MISSING => {
            t!(
                "policy.diagnostics.parentGroupToJoinUnavailable",
                target = param(diag, "target")
            )
        }
        PLACEMENT_PARENT_NOT_GROUP => {
            t!(
                "policy.diagnostics.parentTargetNotGroup",
                target = param(diag, "target")
            )
        }
        PLACEMENT_PARENT_SELF => t!("policy.diagnostics.policySelfMember"),
        PLACEMENT_DUPLICATE_MEMBER => t!(
            "policy.diagnostics.policyDeduplicatedFromParent",
            parent = param(diag, "parent")
        ),
        POLICY_CYCLE => t!(
            "policy.diagnostics.policyGroupCycle",
            cycle = param(diag, "cycle")
        ),
        RULE_TARGET_MISSING => {
            t!(
                "policy.diagnostics.ruleTargetUnavailable",
                target = param(diag, "target")
            )
        }
        RULE_CONDITION_INVALID => {
            t!(
                "policy.diagnostics.invalidRuleCondition",
                condition = param(diag, "condition")
            )
        }
        RULE_MATCH_NOT_LAST => {
            t!("policy.diagnostics.matchRuleNotLast")
        }
        POLICY_UNUSED => t!("policy.diagnostics.policyUnreferenced"),
        POLICY_DISABLED_REFERENCED => {
            t!(
                "policy.diagnostics.disabledPolicyReferenced",
                name = param(diag, "name")
            )
        }
        SOURCE_DIALER_PROXY_MISSING => t!(
            "policy.diagnostics.sourceDialerProxyMissing",
            source = param(diag, "source"),
            target = param(diag, "target")
        ),
        SOURCE_DIALER_PROXY_OVERWRITTEN => t!(
            "policy.diagnostics.sourceDialerProxyOverwritten",
            source = param(diag, "source"),
            count = param(diag, "count"),
            target = param(diag, "target")
        ),
        SOURCE_DIALER_PROXY_CYCLE => t!(
            "policy.diagnostics.sourceDialerProxyCycle",
            cycle = param(diag, "cycle")
        ),
        // Migration diagnostics
        MIGRATION_REGEX_FALLBACK => t!(
            "policy.diagnostics.policyRegexPreserved",
            name = param(diag, "name")
        ),
        MIGRATION_EXCLUDE_INFO_MERGED => t!(
            "policy.diagnostics.policyExcludeMerged",
            name = param(diag, "name")
        ),
        MIGRATION_UNKNOWN_GROUP_TYPE => t!(
            "policy.diagnostics.policyUnknownScheduler",
            name = param(diag, "name"),
            groupType = param(diag, "groupType")
        ),
        MIGRATION_NAME_RENAMED => t!(
            "policy.diagnostics.policyRenamedCollision",
            from = param(diag, "from"),
            to = param(diag, "to")
        ),
        MIGRATION_REPLACES_TRUNCATED => t!(
            "policy.diagnostics.policyKeptFirstReplacement",
            name = param(diag, "name"),
            dropped = param(diag, "dropped")
        ),
        MIGRATION_PLACEMENT_DROPPED => t!(
            "policy.diagnostics.policyParentCleared",
            name = param(diag, "name"),
            target = param(diag, "target")
        ),
        MIGRATION_RULE_TARGET_DEGRADED => t!(
            "policy.diagnostics.ruleTargetUnresolved",
            condition = param(diag, "condition"),
            target = param(diag, "target")
        ),
        MIGRATION_ID_REGENERATED => t!(
            "policy.diagnostics.legacyIdRegenerated",
            from = param(diag, "from"),
            to = param(diag, "to")
        ),
        other if crate::core::sources::diagnostics::is_remote_code(other) => {
            crate::core::sources::diagnostics::message_for(other, &diag.params)
        }
        other => t!("policy.diagnostics.diagnosticTitle", code = other),
    }
}

pub fn localize_diagnostic(diag: &Diagnostic) -> LocalizedDiagnostic {
    LocalizedDiagnostic {
        code: diag.code.clone(),
        severity: diag.severity,
        owner: diag.owner.clone(),
        field: diag.field.clone(),
        params: diag.params.clone(),
        message: format_diagnostic_message(diag),
    }
}

pub fn localize_diagnostics(diags: &[Diagnostic]) -> Vec<LocalizedDiagnostic> {
    diags.iter().map(localize_diagnostic).collect()
}

pub fn format_error_summary(diags: &[Diagnostic]) -> String {
    let sep = t!("core.leak.semicolonSeparator");
    diags
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .map(format_diagnostic_message)
        .collect::<Vec<_>>()
        .join(&sep)
}
