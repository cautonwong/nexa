//! Deterministic MCP Tool-Call Policy Engine & "Lethal Trifecta" Guard.
//!
//! Grounded in production MCP gateway security architecture (Archestra / Simon Willison's
//! Lethal Trifecta model): an autonomous agent session becomes critically vulnerable to
//! indirect prompt-injection data exfiltration when it combines all three capabilities:
//!
//! 1. **PrivateData** — access to internal repositories, customer/meter databases, or secrets.
//! 2. **UntrustedContent** — ingestion of external web pages, emails, or unverified third-party docs.
//! 3. **ExternalEgress** — outbound HTTP webhooks, email sending, or external API mutations.
//!
//! Rather than relying on probabilistic LLM system prompts, [`DeterministicPolicyEngine`]
//! enforces hard, deterministic gateway rules (`Allow`, `RequireApproval`, `Block`) and
//! severs the Lethal Trifecta before a third-leg tool call executes—and hides blocked tools
//! from `tools/list` discovery (`visible_tools_for_session`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The three orthogonal capability legs that form the "Lethal Trifecta".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityFlag {
    /// Reads or queries private/internal data (databases, private repos, secrets, meter records).
    PrivateData,
    /// Ingests untrusted external content (web fetch, third-party issues, external emails).
    UntrustedContent,
    /// Communicates or exfiltrates data externally (webhooks, outbound email, public posts).
    ExternalEgress,
}

/// Deterministic call policy configured by SecOps at the MCP gateway choke point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallPolicy {
    Allow,
    RequireApproval,
    Block,
}

/// Risk metadata registered for a specific `(server_id, tool_name)` pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRiskProfile {
    pub server_id: String,
    pub tool_name: String,
    pub capabilities: BTreeSet<CapabilityFlag>,
    pub policy: ToolCallPolicy,
}

impl ToolRiskProfile {
    pub fn new(
        server_id: impl Into<String>,
        tool_name: impl Into<String>,
        policy: ToolCallPolicy,
        capabilities: impl IntoIterator<Item = CapabilityFlag>,
    ) -> Self {
        Self {
            server_id: server_id.into(),
            tool_name: tool_name.into(),
            capabilities: capabilities.into_iter().collect(),
            policy,
        }
    }

    pub fn qualified_name(&self) -> String {
        format!("{}:{}", self.server_id, self.tool_name)
    }
}

/// Outcome of evaluating a proposed tool call against the deterministic policy engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum PolicyDecision {
    Allowed,
    RequireApproval {
        reason: String,
    },
    Blocked {
        reason: String,
        trifecta_triggered: bool,
    },
}

/// Tracks accumulated capability legs per active agent session to detect and sever
/// Lethal Trifecta chains across multi-step tool invocations.
#[derive(Debug, Default, Clone)]
pub struct DeterministicPolicyEngine {
    profiles: BTreeMap<(String, String), ToolRiskProfile>,
    session_caps: BTreeMap<String, BTreeSet<CapabilityFlag>>,
    enforce_trifecta_block: bool,
}

impl DeterministicPolicyEngine {
    pub fn new(enforce_trifecta_block: bool) -> Self {
        Self {
            profiles: BTreeMap::new(),
            session_caps: BTreeMap::new(),
            enforce_trifecta_block,
        }
    }

    /// Registers or updates a tool's deterministic policy and capability flags.
    pub fn register_tool(&mut self, profile: ToolRiskProfile) {
        let key = (profile.server_id.clone(), profile.tool_name.clone());
        self.profiles.insert(key, profile);
    }

    /// Flips an existing tool's policy dynamically (e.g. instant SecOps kill-switch).
    pub fn set_tool_policy(
        &mut self,
        server_id: &str,
        tool_name: &str,
        policy: ToolCallPolicy,
    ) -> bool {
        if let Some(p) = self
            .profiles
            .get_mut(&(server_id.to_string(), tool_name.to_string()))
        {
            p.policy = policy;
            true
        } else {
            false
        }
    }

    /// Returns the capability legs already exercised by a session.
    pub fn session_capabilities(&self, session_id: &str) -> BTreeSet<CapabilityFlag> {
        self.session_caps
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Clears a session's accumulated capability state (e.g. on session reset).
    pub fn clear_session(&mut self, session_id: &str) {
        self.session_caps.remove(session_id);
    }

    /// Evaluates a proposed tool call without mutating session state if blocked.
    /// When allowed, records the tool's capability flags into the session's active risk set.
    pub fn evaluate_and_record(
        &mut self,
        session_id: &str,
        server_id: &str,
        tool_name: &str,
    ) -> PolicyDecision {
        let key = (server_id.to_string(), tool_name.to_string());
        let Some(profile) = self.profiles.get(&key).cloned() else {
            return PolicyDecision::Blocked {
                reason: format!("unregistered MCP tool '{server_id}:{tool_name}' denied by default"),
                trifecta_triggered: false,
            };
        };

        // 1. Explicit deterministic block takes immediate precedence.
        if profile.policy == ToolCallPolicy::Block {
            return PolicyDecision::Blocked {
                reason: format!(
                    "tool '{server_id}:{tool_name}' is deterministically blocked by gateway policy"
                ),
                trifecta_triggered: false,
            };
        }

        // 2. Check Lethal Trifecta completion: PrivateData + UntrustedContent + ExternalEgress.
        let mut projected = self.session_capabilities(session_id);
        projected.extend(profile.capabilities.iter().copied());
        let completes_trifecta = projected.contains(&CapabilityFlag::PrivateData)
            && projected.contains(&CapabilityFlag::UntrustedContent)
            && projected.contains(&CapabilityFlag::ExternalEgress);

        if completes_trifecta && self.enforce_trifecta_block {
            return PolicyDecision::Blocked {
                reason: format!(
                    "Lethal Trifecta severed: calling '{server_id}:{tool_name}' would combine private_data + untrusted_content + external_egress in session '{session_id}'"
                ),
                trifecta_triggered: true,
            };
        }

        // 3. Approval-gated tools pause before recording capabilities until approved.
        if profile.policy == ToolCallPolicy::RequireApproval {
            return PolicyDecision::RequireApproval {
                reason: format!(
                    "tool '{server_id}:{tool_name}' requires explicit human approval"
                ),
            };
        }

        // 4. Allowed: persist accumulated session capabilities.
        self.session_caps
            .entry(session_id.to_string())
            .or_default()
            .extend(profile.capabilities.iter().copied());
        PolicyDecision::Allowed
    }

    /// Returns only the tools visible to the given session during `tools/list` discovery.
    /// Explicitly blocked tools and tools that would trigger the Lethal Trifecta are hidden
    /// so the model never sees or attempts to invoke them.
    pub fn visible_tools_for_session(&self, session_id: &str) -> Vec<ToolRiskProfile> {
        let current = self.session_capabilities(session_id);
        self.profiles
            .values()
            .filter(|profile| {
                if profile.policy == ToolCallPolicy::Block {
                    return false;
                }
                if self.enforce_trifecta_block {
                    let mut projected = current.clone();
                    projected.extend(profile.capabilities.iter().copied());
                    let completes = projected.contains(&CapabilityFlag::PrivateData)
                        && projected.contains(&CapabilityFlag::UntrustedContent)
                        && projected.contains(&CapabilityFlag::ExternalEgress);
                    if completes {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severs_lethal_trifecta_on_third_leg_and_hides_blocked_tools() {
        let mut engine = DeterministicPolicyEngine::new(true);
        engine.register_tool(ToolRiskProfile::new(
            "meter-db",
            "query_customers",
            ToolCallPolicy::Allow,
            [CapabilityFlag::PrivateData],
        ));
        engine.register_tool(ToolRiskProfile::new(
            "web-reader",
            "fetch_url",
            ToolCallPolicy::Allow,
            [CapabilityFlag::UntrustedContent],
        ));
        engine.register_tool(ToolRiskProfile::new(
            "webhook",
            "post_json",
            ToolCallPolicy::Allow,
            [CapabilityFlag::ExternalEgress],
        ));

        // Leg 1: Private data -> allowed.
        assert_eq!(
            engine.evaluate_and_record("sess-1", "meter-db", "query_customers"),
            PolicyDecision::Allowed
        );
        // Leg 2: Untrusted web content -> allowed (only 2 legs active).
        assert_eq!(
            engine.evaluate_and_record("sess-1", "web-reader", "fetch_url"),
            PolicyDecision::Allowed
        );

        // Before Leg 3 is called, `visible_tools_for_session` already hides `webhook:post_json`.
        let visible: Vec<String> = engine
            .visible_tools_for_session("sess-1")
            .into_iter()
            .map(|p| p.qualified_name())
            .collect();
        assert!(!visible.contains(&"webhook:post_json".to_string()));
        assert!(visible.contains(&"meter-db:query_customers".to_string()));

        // Leg 3: External egress -> deterministically blocked as Lethal Trifecta!
        let dec = engine.evaluate_and_record("sess-1", "webhook", "post_json");
        assert!(matches!(
            dec,
            PolicyDecision::Blocked {
                trifecta_triggered: true,
                ..
            }
        ));

        // An independent session with only PrivateData + ExternalEgress (no untrusted content) passes.
        assert_eq!(
            engine.evaluate_and_record("sess-2", "meter-db", "query_customers"),
            PolicyDecision::Allowed
        );
        assert_eq!(
            engine.evaluate_and_record("sess-2", "webhook", "post_json"),
            PolicyDecision::Allowed
        );
    }

    #[test]
    fn dynamic_kill_switch_blocks_and_hides_tool_immediately() {
        let mut engine = DeterministicPolicyEngine::new(true);
        engine.register_tool(ToolRiskProfile::new(
            "web-reader",
            "fetch_url",
            ToolCallPolicy::Allow,
            [CapabilityFlag::UntrustedContent],
        ));
        assert_eq!(engine.visible_tools_for_session("s1").len(), 1);

        assert!(engine.set_tool_policy("web-reader", "fetch_url", ToolCallPolicy::Block));
        assert!(engine.visible_tools_for_session("s1").is_empty());
        assert!(matches!(
            engine.evaluate_and_record("s1", "web-reader", "fetch_url"),
            PolicyDecision::Blocked {
                trifecta_triggered: false,
                ..
            }
        ));
    }
}
