use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use hexagents_domain::{AgentState, ApprovalRequest, ApprovalToken};

use crate::error::PolicyError;

/// Explicit human approval broker managing request lifecycle, short-lived single-use
/// token issuance, and replay/forgery prevention.
///
/// Architectural invariant (Human Authority): observed [`AgentState`] values NEVER
/// authorize automatic approvals.
#[derive(Debug, Default)]
pub struct ApprovalBroker {
    requests: HashMap<String, ApprovalRequest>,
    issued_tokens: HashMap<String, ApprovalToken>,
    consumed_token_ids: HashSet<String>,
}

impl ApprovalBroker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Human Authority invariant check: rejects any attempt to derive an approval
    /// from an observed [`AgentState`].
    pub fn assert_state_never_approves(state: &AgentState) -> Result<(), PolicyError> {
        debug_assert!(!state.authorizes_auto_approval());
        Err(PolicyError::StateCannotApprove {
            state: state.as_str().to_string(),
        })
    }

    /// Creates and stores a new pending [`ApprovalRequest`].
    pub fn request_approval(
        &mut self,
        run_id: impl Into<String>,
        session_id: Option<String>,
        action: impl Into<String>,
        reason: impl Into<String>,
        ttl_secs: i64,
        now: DateTime<Utc>,
    ) -> ApprovalRequest {
        let req = ApprovalRequest::new(run_id, session_id, action, reason, ttl_secs, now);
        self.requests.insert(req.id.clone(), req.clone());
        req
    }

    /// Explicitly approves a pending request on behalf of a human operator and
    /// issues a short-lived, single-action, single-use [`ApprovalToken`].
    pub fn approve_request(
        &mut self,
        request_id: &str,
        token_ttl_secs: i64,
        now: DateTime<Utc>,
    ) -> Result<ApprovalToken, PolicyError> {
        let req =
            self.requests
                .get_mut(request_id)
                .ok_or_else(|| PolicyError::RequestNotFound {
                    request_id: request_id.to_string(),
                })?;

        req.approve(now)?;
        let token = ApprovalToken::issue(req, token_ttl_secs, now)?;
        self.issued_tokens.insert(token.id.clone(), token.clone());
        Ok(token)
    }

    /// Explicitly denies a pending request on behalf of a human operator.
    pub fn deny_request(
        &mut self,
        request_id: &str,
        now: DateTime<Utc>,
    ) -> Result<ApprovalRequest, PolicyError> {
        let req =
            self.requests
                .get_mut(request_id)
                .ok_or_else(|| PolicyError::RequestNotFound {
                    request_id: request_id.to_string(),
                })?;
        req.deny(now);
        Ok(req.clone())
    }

    /// Validates a supplied [`ApprovalToken`] against the broker's authoritative
    /// registry and consumes it atomically so it can never be replayed.
    ///
    /// Rejects forged, tampered, replayed, expired, wrong-run, and wrong-action tokens.
    pub fn verify_and_consume_token(
        &mut self,
        supplied: &ApprovalToken,
        run_id: &str,
        action: &str,
        now: DateTime<Utc>,
    ) -> Result<(), PolicyError> {
        if self.consumed_token_ids.contains(&supplied.id) {
            return Err(PolicyError::ReplayedToken {
                token_id: supplied.id.clone(),
            });
        }

        let stored =
            self.issued_tokens
                .get_mut(&supplied.id)
                .ok_or_else(|| PolicyError::ForgedToken {
                    token_id: supplied.id.clone(),
                })?;

        // Detect tampering with fields of an otherwise known token ID.
        if stored.request_id != supplied.request_id
            || stored.run_id != supplied.run_id
            || stored.action != supplied.action
            || stored.expires_at != supplied.expires_at
        {
            return Err(PolicyError::ForgedToken {
                token_id: supplied.id.clone(),
            });
        }

        if stored.consumed_at.is_some() {
            return Err(PolicyError::ReplayedToken {
                token_id: stored.id.clone(),
            });
        }

        if now > stored.expires_at {
            return Err(PolicyError::ExpiredToken {
                token_id: stored.id.clone(),
                expired_at: stored.expires_at.to_rfc3339(),
            });
        }

        if stored.run_id != run_id {
            return Err(PolicyError::RunMismatch {
                expected: stored.run_id.clone(),
                actual: run_id.to_string(),
            });
        }

        if stored.action != action {
            return Err(PolicyError::ActionMismatch {
                expected: stored.action.clone(),
                actual: action.to_string(),
            });
        }

        stored.validate_and_consume_for_run(run_id, action, now)?;
        self.consumed_token_ids.insert(stored.id.clone());
        Ok(())
    }

    /// Returns a stored approval request by ID, if present.
    pub fn get_request(&self, request_id: &str) -> Option<&ApprovalRequest> {
        self.requests.get(request_id)
    }

    /// Returns the number of tokens consumed by this broker.
    pub fn consumed_count(&self) -> usize {
        self.consumed_token_ids.len()
    }
}
