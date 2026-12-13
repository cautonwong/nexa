//! Privacy-Preserving Hybrid Local/Cloud AI Model Router.
//!
//! Grounded in production enterprise AI gateway security (Archestra / LiteLLM):
//! - `Restricted` payloads (firmware secrets, private meter records, internal credentials)
//!   MUST route **strictly to healthy local endpoints** (e.g. Ollama / vLLM on-prem) and
//!   fail closed if no local model is healthy—never leaking to external cloud APIs.
//! - `Internal` / `Public` payloads may fall back to cloud endpoints only after passing
//!   deterministic secret/PII redaction, selecting the lowest-cost healthy model whose
//!   context window fits `required_tokens`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataClassification {
    Public,
    Internal,
    Restricted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEndpoint {
    pub id: String,
    pub provider: String,
    pub is_local: bool,
    pub max_context_tokens: u32,
    pub cost_per_1k_microusd: u64,
    pub healthy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingDecision {
    pub selected_endpoint_id: String,
    pub routed_locally: bool,
    pub redacted_prompt: String,
    pub redactions_applied: usize,
    pub estimated_cost_microusd: u64,
}

/// Deterministic hybrid model router enforcing locality and secret redaction.
#[derive(Debug, Default, Clone)]
pub struct HybridModelRouter {
    endpoints: Vec<ModelEndpoint>,
}

impl HybridModelRouter {
    pub fn new(endpoints: Vec<ModelEndpoint>) -> Self {
        Self { endpoints }
    }

    pub fn set_health(&mut self, endpoint_id: &str, healthy: bool) -> bool {
        if let Some(ep) = self.endpoints.iter_mut().find(|e| e.id == endpoint_id) {
            ep.healthy = healthy;
            true
        } else {
            false
        }
    }

    /// Routes a prompt with strict locality enforcement for `Restricted` data and
    /// deterministic secret redaction before any cloud fallback.
    pub fn route(
        &self,
        classification: DataClassification,
        required_tokens: u32,
        prompt: &str,
    ) -> Result<RoutingDecision, String> {
        let mut candidates: Vec<&ModelEndpoint> = self
            .endpoints
            .iter()
            .filter(|e| e.healthy && e.max_context_tokens >= required_tokens)
            .filter(|e| match classification {
                DataClassification::Restricted => e.is_local,
                DataClassification::Internal | DataClassification::Public => true,
            })
            .collect();

        if candidates.is_empty() {
            return Err(match classification {
                DataClassification::Restricted => {
                    "fail-closed: no healthy local model endpoint available for Restricted data".into()
                }
                _ => format!(
                    "no healthy model endpoint satisfies context requirement ({required_tokens} tokens)"
                ),
            });
        }

        // Prefer local endpoints first for Internal data, then lowest cost per 1k tokens.
        candidates.sort_by(|a, b| {
            let local_pref = if classification == DataClassification::Internal {
                b.is_local.cmp(&a.is_local)
            } else {
                std::cmp::Ordering::Equal
            };
            local_pref
                .then_with(|| a.cost_per_1k_microusd.cmp(&b.cost_per_1k_microusd))
                .then_with(|| a.id.cmp(&b.id))
        });

        let chosen = candidates[0];
        let (redacted_prompt, redactions_applied) = if chosen.is_local {
            (prompt.to_string(), 0)
        } else {
            redact_cloud_secrets(prompt)
        };

        let est_cost = (required_tokens as u64).saturating_mul(chosen.cost_per_1k_microusd) / 1000;

        Ok(RoutingDecision {
            selected_endpoint_id: chosen.id.clone(),
            routed_locally: chosen.is_local,
            redacted_prompt,
            redactions_applied,
            estimated_cost_microusd: est_cost,
        })
    }
}

/// Deterministically strips API keys, Bearer tokens, and inline passwords before cloud egress.
pub fn redact_cloud_secrets(prompt: &str) -> (String, usize) {
    let mut out = Vec::new();
    let mut count = 0usize;
    let mut next_is_bearer = false;

    for raw in prompt.split_whitespace() {
        let clean = raw.trim_matches(|c: char| c == ',' || c == ';' || c == '"' || c == '\'');
        if next_is_bearer {
            out.push("[REDACTED_BEARER]".to_string());
            count += 1;
            next_is_bearer = false;
            continue;
        }
        if clean.eq_ignore_ascii_case("bearer") {
            out.push(raw.to_string());
            next_is_bearer = true;
            continue;
        }
        if clean.starts_with("sk-") && clean.len() >= 10 {
            out.push("[REDACTED_KEY]".to_string());
            count += 1;
            continue;
        }
        if let Some((k, _)) = clean.split_once('=') {
            let kl = k.to_ascii_lowercase();
            if kl.contains("password") || kl.contains("secret") || kl.contains("token") {
                out.push(format!("{k}=[REDACTED]"));
                count += 1;
                continue;
            }
        }
        out.push(raw.to_string());
    }

    (out.join(" "), count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_local_only_for_restricted_and_redacts_secrets_on_cloud_fallback() {
        let mut router = HybridModelRouter::new(vec![
            ModelEndpoint {
                id: "ollama-qwen27b".into(),
                provider: "ollama".into(),
                is_local: true,
                max_context_tokens: 32_768,
                cost_per_1k_microusd: 0,
                healthy: true,
            },
            ModelEndpoint {
                id: "cloud-pro".into(),
                provider: "cloud".into(),
                is_local: false,
                max_context_tokens: 200_000,
                cost_per_1k_microusd: 3_000,
                healthy: true,
            },
        ]);

        // Restricted data routes locally with zero redaction needed.
        let r1 = router
            .route(DataClassification::Restricted, 4_000, "analyze meter key sk-local999999")
            .unwrap();
        assert_eq!(r1.selected_endpoint_id, "ollama-qwen27b");
        assert!(r1.routed_locally);

        // If local model goes down, Restricted data MUST fail closed (never leak to cloud).
        assert!(router.set_health("ollama-qwen27b", false));
        assert!(router
            .route(DataClassification::Restricted, 4_000, "secret firmware dump")
            .is_err());

        // Public/Internal prompt falls back to cloud ONLY after deterministic secret redaction.
        let r2 = router
            .route(
                DataClassification::Internal,
                4_000,
                "debug auth Bearer tok12345 with password=MyPass!",
            )
            .unwrap();
        assert_eq!(r2.selected_endpoint_id, "cloud-pro");
        assert!(!r2.routed_locally);
        assert_eq!(r2.redactions_applied, 2);
        assert!(!r2.redacted_prompt.contains("tok12345"));
        assert!(!r2.redacted_prompt.contains("MyPass!"));
    }
}
