//! Enterprise MCP Governance: Access Groups, Cross-Server Toolsets, Team Budgets & Per-Tool Cost Ledger.
//!
//! Grounded in LiteLLM Enterprise MCP Gateway architecture:
//! - **Two-Layer Resource Control**:
//!   1. [`AccessGroup`]: blesses a named subset of MCP servers and overlays them onto a team.
//!   2. [`CrossServerToolset`]: bundles specific `(server_id, tool_name)` calls *across* multiple
//!      MCP servers (tagged with a [`RiskTier`]) and assigns them to teams.
//! - **Per-Team Budgets & Per-Tool Cost Tracking**:
//!   - All monetary amounts use exact integer **microdollars** (`1_000_000 microusd = $1.00`)
//!     to eliminate IEEE-754 floating-point drift in financial ledgers.
//!   - Supports default cost-per-query per MCP server, overridable at individual tool granularity.
//!   - Enforces hard `max_budget_microusd` (blocks call with [`EnterpriseDecision::BudgetExceeded`])
//!     and emits non-blocking `soft_budget_alert` when crossing `soft_budget_microusd`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Risk classification assigned to toolsets and individual tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskTier {
    Low,
    Medium,
    High,
}

/// Named set of blessed MCP servers that can be overlaid onto one or more teams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessGroup {
    pub name: String,
    pub allowed_servers: BTreeSet<String>,
}

impl AccessGroup {
    pub fn new(
        name: impl Into<String>,
        servers: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            name: name.into(),
            allowed_servers: servers.into_iter().map(Into::into).collect(),
        }
    }
}

/// Reusable set of specific `(server_id, tool_name)` pairs spanning multiple MCP servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossServerToolset {
    pub name: String,
    pub risk_tier: RiskTier,
    pub tools: BTreeSet<(String, String)>,
}

impl CrossServerToolset {
    pub fn new(
        name: impl Into<String>,
        risk_tier: RiskTier,
        tools: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        Self {
            name: name.into(),
            risk_tier,
            tools: tools
                .into_iter()
                .map(|(s, t)| (s.into(), t.into()))
                .collect(),
        }
    }
}

/// Per-team resource access and budget policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamPolicy {
    pub team_id: String,
    pub access_groups: BTreeSet<String>,
    pub toolsets: BTreeSet<String>,
    /// Soft alert threshold in microdollars (1 USD = 1_000_000 microusd).
    pub soft_budget_microusd: u64,
    /// Hard spending cap in microdollars; calls exceeding this cap are rejected.
    pub max_budget_microusd: u64,
}

/// Cost catalog configuring default cost per MCP server and per-tool overrides (in microdollars).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostCatalog {
    pub server_default_microusd: BTreeMap<String, u64>,
    pub tool_override_microusd: BTreeMap<(String, String), u64>,
}

impl CostCatalog {
    pub fn set_server_default(&mut self, server_id: impl Into<String>, cost_microusd: u64) {
        self.server_default_microusd
            .insert(server_id.into(), cost_microusd);
    }

    pub fn set_tool_cost(
        &mut self,
        server_id: impl Into<String>,
        tool_name: impl Into<String>,
        cost_microusd: u64,
    ) {
        self.tool_override_microusd
            .insert((server_id.into(), tool_name.into()), cost_microusd);
    }

    /// Resolves exact cost in microdollars: tool-level override > server default > 0.
    pub fn resolve_cost_microusd(&self, server_id: &str, tool_name: &str) -> u64 {
        self.tool_override_microusd
            .get(&(server_id.to_string(), tool_name.to_string()))
            .copied()
            .or_else(|| self.server_default_microusd.get(server_id).copied())
            .unwrap_or(0)
    }
}

/// Cumulative spend summary for a team.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSpendSnapshot {
    pub team_id: String,
    pub total_spent_microusd: u64,
    pub soft_budget_microusd: u64,
    pub max_budget_microusd: u64,
    pub total_calls: u64,
    pub soft_alert_triggered: bool,
    pub spend_by_tool: BTreeMap<String, u64>,
}

/// Outcome of evaluating a team's MCP tool call against access groups, toolsets, and budgets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EnterpriseDecision {
    Allowed {
        cost_microusd: u64,
        team_spent_microusd: u64,
        soft_budget_alert: bool,
    },
    Unauthorized {
        reason: String,
    },
    BudgetExceeded {
        cost_microusd: u64,
        team_spent_microusd: u64,
        max_budget_microusd: u64,
    },
}

/// Unified Enterprise MCP Governor enforcing access groups, cross-server toolsets,
/// per-team budgets, and per-tool cost accounting.
#[derive(Debug, Default, Clone)]
pub struct EnterpriseMcpGovernor {
    access_groups: BTreeMap<String, AccessGroup>,
    toolsets: BTreeMap<String, CrossServerToolset>,
    teams: BTreeMap<String, TeamPolicy>,
    pub costs: CostCatalog,
    team_spent: BTreeMap<String, u64>,
    team_calls: BTreeMap<String, u64>,
    team_tool_spend: BTreeMap<String, BTreeMap<String, u64>>,
}

impl EnterpriseMcpGovernor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_access_group(&mut self, group: AccessGroup) {
        self.access_groups.insert(group.name.clone(), group);
    }

    pub fn register_toolset(&mut self, toolset: CrossServerToolset) {
        self.toolsets.insert(toolset.name.clone(), toolset);
    }

    pub fn register_team(&mut self, team: TeamPolicy) {
        self.teams.insert(team.team_id.clone(), team);
    }

    /// Checks whether a team is authorized to invoke `(server_id, tool_name)` via either
    /// an assigned `AccessGroup` (whole server blessed) or an assigned `CrossServerToolset`.
    pub fn is_team_authorized(&self, team_id: &str, server_id: &str, tool_name: &str) -> bool {
        let Some(team) = self.teams.get(team_id) else {
            return false;
        };

        let in_access_group = team.access_groups.iter().any(|group_name| {
            self.access_groups
                .get(group_name)
                .is_some_and(|g| g.allowed_servers.contains(server_id))
        });
        if in_access_group {
            return true;
        }

        let key = (server_id.to_string(), tool_name.to_string());
        team.toolsets.iter().any(|ts_name| {
            self.toolsets
                .get(ts_name)
                .is_some_and(|ts| ts.tools.contains(&key))
        })
    }

    /// Authorizes, prices, checks soft/max budgets, and charges a tool call atomically.
    pub fn authorize_and_charge(
        &mut self,
        team_id: &str,
        server_id: &str,
        tool_name: &str,
    ) -> EnterpriseDecision {
        let Some(team) = self.teams.get(team_id).cloned() else {
            return EnterpriseDecision::Unauthorized {
                reason: format!("unknown team '{team_id}'"),
            };
        };

        if !self.is_team_authorized(team_id, server_id, tool_name) {
            return EnterpriseDecision::Unauthorized {
                reason: format!(
                    "team '{team_id}' lacks access group or toolset grant for '{server_id}:{tool_name}'"
                ),
            };
        }

        let cost = self.costs.resolve_cost_microusd(server_id, tool_name);
        let current_spent = self.team_spent.get(team_id).copied().unwrap_or(0);
        let projected = current_spent.saturating_add(cost);

        if team.max_budget_microusd > 0 && projected > team.max_budget_microusd {
            return EnterpriseDecision::BudgetExceeded {
                cost_microusd: cost,
                team_spent_microusd: current_spent,
                max_budget_microusd: team.max_budget_microusd,
            };
        }

        self.team_spent.insert(team_id.to_string(), projected);
        *self.team_calls.entry(team_id.to_string()).or_insert(0) += 1;
        let qualified = format!("{server_id}:{tool_name}");
        *self
            .team_tool_spend
            .entry(team_id.to_string())
            .or_default()
            .entry(qualified)
            .or_insert(0) += cost;

        let soft_alert = team.soft_budget_microusd > 0 && projected >= team.soft_budget_microusd;
        EnterpriseDecision::Allowed {
            cost_microusd: cost,
            team_spent_microusd: projected,
            soft_budget_alert: soft_alert,
        }
    }

    /// Returns a budget and spend snapshot for every registered team.
    pub fn budget_snapshots(&self) -> Vec<TeamSpendSnapshot> {
        self.teams
            .values()
            .map(|t| {
                let spent = self.team_spent.get(&t.team_id).copied().unwrap_or(0);
                TeamSpendSnapshot {
                    team_id: t.team_id.clone(),
                    total_spent_microusd: spent,
                    soft_budget_microusd: t.soft_budget_microusd,
                    max_budget_microusd: t.max_budget_microusd,
                    total_calls: self.team_calls.get(&t.team_id).copied().unwrap_or(0),
                    soft_alert_triggered: t.soft_budget_microusd > 0
                        && spent >= t.soft_budget_microusd,
                    spend_by_tool: self
                        .team_tool_spend
                        .get(&t.team_id)
                        .cloned()
                        .unwrap_or_default(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_access_groups_cross_server_toolsets_and_soft_hard_budgets() {
        let mut gov = EnterpriseMcpGovernor::new();
        gov.register_access_group(AccessGroup::new("meter-ops", ["dlms-server"]));
        gov.register_toolset(CrossServerToolset::new(
            "docs-and-chat",
            RiskTier::Low,
            [
                ("slack", "post_summary"),
                ("deepwiki", "search_docs"),
            ],
        ));
        gov.register_team(TeamPolicy {
            team_id: "firmware-eng".into(),
            access_groups: ["meter-ops".into()].into_iter().collect(),
            toolsets: ["docs-and-chat".into()].into_iter().collect(),
            soft_budget_microusd: 15_000, // $0.015
            max_budget_microusd: 25_000,  // $0.025
        });

        // Server default = $0.005 (5_000), tool override = $0.012 (12_000).
        gov.costs.set_server_default("dlms-server", 5_000);
        gov.costs.set_tool_cost("deepwiki", "search_docs", 12_000);

        // Unauthorized server/tool is rejected.
        assert!(matches!(
            gov.authorize_and_charge("firmware-eng", "slack", "delete_channel"),
            EnterpriseDecision::Unauthorized { .. }
        ));

        // Call 1 via AccessGroup: 5_000 microusd (below soft budget 15_000).
        assert_eq!(
            gov.authorize_and_charge("firmware-eng", "dlms-server", "read_obis"),
            EnterpriseDecision::Allowed {
                cost_microusd: 5_000,
                team_spent_microusd: 5_000,
                soft_budget_alert: false,
            }
        );

        // Call 2 via CrossServerToolset: 12_000 -> total 17_000 (>= soft 15_000, <= max 25_000).
        assert_eq!(
            gov.authorize_and_charge("firmware-eng", "deepwiki", "search_docs"),
            EnterpriseDecision::Allowed {
                cost_microusd: 12_000,
                team_spent_microusd: 17_000,
                soft_budget_alert: true,
            }
        );

        // Call 3: 12_000 -> projected 29_000 (> max 25_000) => hard BudgetExceeded!
        assert_eq!(
            gov.authorize_and_charge("firmware-eng", "deepwiki", "search_docs"),
            EnterpriseDecision::BudgetExceeded {
                cost_microusd: 12_000,
                team_spent_microusd: 17_000,
                max_budget_microusd: 25_000,
            }
        );

        let snaps = gov.budget_snapshots();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].total_calls, 2);
        assert_eq!(snaps[0].total_spent_microusd, 17_000);
        assert!(snaps[0].soft_alert_triggered);
    }
}
