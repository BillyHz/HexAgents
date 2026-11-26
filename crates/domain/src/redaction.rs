use serde_json::Value;

/// Replacement token inserted in place of detected credentials or secrets.
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

/// Known provider token prefixes that must always be redacted when followed by
/// token characters.
const SECRET_PREFIXES: &[&str] = &[
    "github_pat_",
    "sk-ant-",
    "sk-proj-",
    "sk-live-",
    "sk-test-",
    "sk-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "AIza",
    "AKIA",
];

/// Case-insensitive key names whose values must be redacted in key=value or key: value pairs.
const SENSITIVE_KEY_EXACT: &[&str] = &[
    "openai_api_key",
    "anthropic_api_key",
    "gemini_api_key",
    "google_api_key",
    "aws_secret_access_key",
    "aws_access_key_id",
    "github_token",
    "gh_token",
    "api_key",
    "apikey",
    "access_token",
    "auth_token",
    "refresh_token",
    "client_secret",
    "private_key",
    "password",
    "passwd",
    "secret",
    "token",
];

/// Deterministically redacts common API keys, bearer tokens, and sensitive key/value
/// assignments from arbitrary text (terminal logs, prompts, error messages).
///
/// Implemented without regex backtracking so it runs in linear time over large
/// terminal buffers with zero ReDoS risk.
pub fn redact_secrets(input: &str) -> String {
    let pass1 = redact_key_value_assignments(input);
    let pass2 = redact_bearer_tokens(&pass1);
    redact_prefixed_tokens(&pass2)
}

/// Redacts all sensitive keys and string values within a [`serde_json::Value`].
pub fn redact_json_value(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(redact_secrets(s)),
        Value::Array(items) => Value::Array(items.iter().map(redact_json_value).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_key(k) {
                    out.insert(k.clone(), Value::String(REDACTED_PLACEHOLDER.to_string()));
                } else {
                    out.insert(k.clone(), redact_json_value(v));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Redacts a JSON string payload. If `raw` is valid JSON, redacts structurally
/// (key-aware + string-aware) and re-serializes; otherwise falls back to plain
/// text redaction.
pub fn redact_json_string(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(val) => {
            serde_json::to_string(&redact_json_value(&val)).unwrap_or_else(|_| redact_secrets(raw))
        }
        Err(_) => redact_secrets(raw),
    }
}

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    if SENSITIVE_KEY_EXACT.contains(&lower.as_str()) {
        return true;
    }
    lower.ends_with("_api_key")
        || lower.ends_with("_secret")
        || lower.ends_with("_token")
        || lower.ends_with("_password")
        || lower.ends_with("_private_key")
}

fn is_key_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/' | b'+' | b'=')
}

fn redact_key_value_assignments(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if is_key_char(bytes[i]) {
            let key_start = i;
            while i < len && is_key_char(bytes[i]) {
                i += 1;
            }
            let key = &input[key_start..i];
            out.push_str(key);

            if is_sensitive_key(key) {
                // Handle optional closing quote when key itself is quoted (e.g. JSON `"password":"..."`).
                let mut sep_idx = i;
                if key_start > 0
                    && matches!(bytes[key_start - 1], b'"' | b'\'')
                    && sep_idx < len
                    && bytes[sep_idx] == bytes[key_start - 1]
                {
                    sep_idx += 1;
                }
                // Skip optional horizontal whitespace before separator.
                while sep_idx < len && matches!(bytes[sep_idx], b' ' | b'\t') {
                    sep_idx += 1;
                }
                if sep_idx < len && matches!(bytes[sep_idx], b'=' | b':') {
                    // Emit optional closing quote, whitespace, and separator.
                    out.push_str(&input[i..=sep_idx]);
                    i = sep_idx + 1;

                    // Preserve horizontal whitespace after separator.
                    let ws_start = i;
                    while i < len && matches!(bytes[i], b' ' | b'\t') {
                        i += 1;
                    }
                    out.push_str(&input[ws_start..i]);

                    if i < len {
                        // Handle quoted value ("..." or '...').
                        if matches!(bytes[i], b'"' | b'\'') {
                            let quote = bytes[i];
                            out.push(quote as char);
                            i += 1;
                            while i < len {
                                if bytes[i] == b'\\' && i + 1 < len {
                                    i += 2;
                                    continue;
                                }
                                if bytes[i] == quote {
                                    break;
                                }
                                i += 1;
                            }
                            out.push_str(REDACTED_PLACEHOLDER);
                            if i < len && bytes[i] == quote {
                                out.push(quote as char);
                                i += 1;
                            }
                        } else {
                            // Unquoted value until whitespace or common delimiter.
                            let val_start = i;
                            while i < len
                                && !bytes[i].is_ascii_whitespace()
                                && !matches!(
                                    bytes[i],
                                    b',' | b';' | b')' | b']' | b'}' | b'"' | b'\''
                                )
                            {
                                i += 1;
                            }
                            if i > val_start {
                                out.push_str(REDACTED_PLACEHOLDER);
                            }
                        }
                    }
                }
            }
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if i + 7 <= len
            && input[i..i + 6].eq_ignore_ascii_case("bearer")
            && matches!(bytes[i + 6], b' ' | b'\t')
            && (i == 0 || !is_key_char(bytes[i - 1]))
        {
            out.push_str(&input[i..i + 6]);
            i += 6;
            while i < len && matches!(bytes[i], b' ' | b'\t') {
                out.push(bytes[i] as char);
                i += 1;
            }
            let tok_start = i;
            while i < len && is_token_char(bytes[i]) {
                i += 1;
            }
            if i > tok_start {
                out.push_str(REDACTED_PLACEHOLDER);
            }
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    out
}

fn redact_prefixed_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        let at_boundary = i == 0 || !is_key_char(bytes[i - 1]);
        let matched_prefix = if at_boundary {
            SECRET_PREFIXES
                .iter()
                .copied()
                .find(|prefix| input[i..].starts_with(prefix))
        } else {
            None
        };

        if let Some(prefix) = matched_prefix {
            let mut end = i + prefix.len();
            while end < len && is_token_char(bytes[end]) {
                end += 1;
            }
            // Require at least 8 characters after the prefix to avoid redacting
            // short benign identifiers like `sk-1` or `AKIA`.
            if end - (i + prefix.len()) >= 8 {
                out.push_str(REDACTED_PLACEHOLDER);
                i = end;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_provider_keys_and_bearer_tokens() {
        let sample = "export OPENAI_API_KEY=sk-proj-abc1234567890xyz\n\
                      Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.payload.sig\n\
                      ghp_0123456789abcdef0123456789abcdef0123\n\
                      AIzaSyDummyKeyValue1234567890\n\
                      AKIAIOSFODNN7EXAMPLE\n\
                      password=\"super_secret_pw\"";
        let redacted = redact_secrets(sample);

        assert!(!redacted.contains("sk-proj-abc1234567890xyz"));
        assert!(!redacted.contains("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9"));
        assert!(!redacted.contains("ghp_0123456789abcdef"));
        assert!(!redacted.contains("AIzaSyDummyKeyValue1234567890"));
        assert!(!redacted.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!redacted.contains("super_secret_pw"));
        assert!(redacted.contains("OPENAI_API_KEY=[REDACTED]"));
        assert!(redacted.contains("Authorization: Bearer [REDACTED]"));
        assert!(redacted.contains("password=\"[REDACTED]\""));
    }

    #[test]
    fn preserves_normal_non_secret_output() {
        let safe = "Running cargo test --workspace\n28 passed; 0 failed in 0.14s";
        assert_eq!(redact_secrets(safe), safe);
    }

    #[test]
    fn redacts_json_payloads_structurally() {
        let raw = r#"{"prompt":"use sk-live-1234567890abcdef","api_key":"top-secret","ok":true}"#;
        let redacted = redact_json_string(raw);
        let parsed: Value = serde_json::from_str(&redacted).unwrap();
        assert_eq!(parsed["api_key"], REDACTED_PLACEHOLDER);
        assert_eq!(parsed["prompt"], "use [REDACTED]");
        assert_eq!(parsed["ok"], true);
    }
}
