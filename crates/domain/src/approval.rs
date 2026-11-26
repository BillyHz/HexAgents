use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, Result};

/// Status of an explicit human approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
    Expired,
}

impl ApprovalStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }
}

/// Explicit human decision required before a privileged or destructive action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub run_id: String,
    pub session_id: Option<String>,
    pub action: String,
    pub reason: String,
    pub status: ApprovalStatus,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
}

impl ApprovalRequest {
    /// Creates a new pending approval request with a bounded expiration window.
    pub fn new(
        run_id: impl Into<String>,
        session_id: Option<String>,
        action: impl Into<String>,
        reason: impl Into<String>,
        ttl_secs: i64,
        now: DateTime<Utc>,
    ) -> Self {
        let ttl = Duration::seconds(ttl_secs.max(1));
        Self {
            id: Uuid::new_v4().to_string(),
            run_id: run_id.into(),
            session_id,
            action: action.into(),
            reason: reason.into(),
            status: ApprovalStatus::Pending,
            created_at: now,
            expires_at: now + ttl,
            decided_at: None,
        }
    }

    /// Marks this request as explicitly approved by a human operator.
    pub fn approve(&mut self, now: DateTime<Utc>) -> Result<()> {
        if self.status != ApprovalStatus::Pending {
            return Err(DomainError::ApprovalRequestNotPending {
                request_id: self.id.clone(),
                status: self.status.as_str().to_string(),
            });
        }
        if now > self.expires_at {
            self.status = ApprovalStatus::Expired;
            return Err(DomainError::ApprovalTokenExpired {
                expired_at: self.expires_at.to_rfc3339(),
            });
        }
        self.status = ApprovalStatus::Approved;
        self.decided_at = Some(now);
        Ok(())
    }

    /// Marks this request as explicitly denied by a human operator.
    pub fn deny(&mut self, now: DateTime<Utc>) {
        self.status = ApprovalStatus::Denied;
        self.decided_at = Some(now);
    }
}

/// Short-lived, single-action, single-use authorization token issued only after
/// an explicit human [`ApprovalRequest`] has been approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalToken {
    pub id: String,
    pub request_id: String,
    pub run_id: String,
    pub action: String,
    pub issued_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub consumed_at: Option<DateTime<Utc>>,
}

impl ApprovalToken {
    /// Issues a short-lived token bound to a single approved request, run, and action.
    pub fn issue(request: &ApprovalRequest, ttl_secs: i64, now: DateTime<Utc>) -> Result<Self> {
        if request.status != ApprovalStatus::Approved {
            return Err(DomainError::ApprovalRequestNotApproved {
                request_id: request.id.clone(),
                status: request.status.as_str().to_string(),
            });
        }
        if now > request.expires_at {
            return Err(DomainError::ApprovalTokenExpired {
                expired_at: request.expires_at.to_rfc3339(),
            });
        }
        let ttl = Duration::seconds(ttl_secs.clamp(1, 300));
        Ok(Self {
            id: format!("appr-{}", Uuid::new_v4()),
            request_id: request.id.clone(),
            run_id: request.run_id.clone(),
            action: request.action.clone(),
            issued_at: now,
            expires_at: now + ttl,
            consumed_at: None,
        })
    }

    /// Validates action binding, expiration, and single-use invariants, then marks
    /// the token as consumed.
    pub fn validate_and_consume(&mut self, action: &str, now: DateTime<Utc>) -> Result<()> {
        let expected_run = self.run_id.clone();
        self.validate_and_consume_for_run(&expected_run, action, now)
    }

    /// Validates run binding, action binding, expiration, and single-use invariants,
    /// then marks the token as consumed.
    pub fn validate_and_consume_for_run(
        &mut self,
        run_id: &str,
        action: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        if self.consumed_at.is_some() {
            return Err(DomainError::ApprovalTokenAlreadyUsed {
                token_id: self.id.clone(),
            });
        }
        if now > self.expires_at {
            return Err(DomainError::ApprovalTokenExpired {
                expired_at: self.expires_at.to_rfc3339(),
            });
        }
        if self.run_id != run_id {
            return Err(DomainError::ApprovalTokenRunMismatch {
                expected: self.run_id.clone(),
                actual: run_id.to_string(),
            });
        }
        if self.action != action {
            return Err(DomainError::ApprovalTokenActionMismatch {
                expected: self.action.clone(),
                actual: action.to_string(),
            });
        }
        self.consumed_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_requires_approved_request_and_enforces_single_use() {
        let now = Utc::now();
        let mut req = ApprovalRequest::new(
            "run-1",
            Some("sess-1".to_string()),
            "git.push",
            "Push feature branch",
            60,
            now,
        );

        // Cannot issue token while pending.
        assert!(ApprovalToken::issue(&req, 30, now).is_err());

        req.approve(now).unwrap();
        let mut token = ApprovalToken::issue(&req, 30, now).unwrap();

        // Wrong action fails without consuming.
        assert!(matches!(
            token.validate_and_consume("rm.rf", now),
            Err(DomainError::ApprovalTokenActionMismatch { .. })
        ));

        // Correct action succeeds once.
        token.validate_and_consume("git.push", now).unwrap();

        // Second use fails.
        assert!(matches!(
            token.validate_and_consume("git.push", now),
            Err(DomainError::ApprovalTokenAlreadyUsed { .. })
        ));
    }

    #[test]
    fn expired_token_is_rejected() {
        let now = Utc::now();
        let mut req = ApprovalRequest::new("run-1", None, "shell.exec", "Run deploy", 60, now);
        req.approve(now).unwrap();
        let mut token = ApprovalToken::issue(&req, 10, now).unwrap();

        let later = now + Duration::seconds(11);
        assert!(matches!(
            token.validate_and_consume("shell.exec", later),
            Err(DomainError::ApprovalTokenExpired { .. })
        ));
    }
}
