// SPDX-License-Identifier: Apache-2.0
//! Tokens for a node without an identity provider, signed with the node's own secret.

use std::time::{SystemTime, UNIX_EPOCH};

use jsonwebtoken::{encode, EncodingKey, Header};
use serde_json::json;

use crate::AuthError;

/// What the holder of a token may do on a Ferrum node.
pub const ROLES: [&str; 3] = ["collector", "analyst", "admin"];

/// A signed token (HS256) for `name`, valid for `hours`. Ferrum accepts at most 24.
pub fn local_token(secret: &str, name: &str, role: &str, hours: u64) -> Result<String, AuthError> {
    if secret.len() < 32 {
        return Err(AuthError::Config(
            "the secret needs 32 characters or more".into(),
        ));
    }
    if !ROLES.contains(&role) {
        return Err(AuthError::Config(format!(
            "role {role}: choose one of {}",
            ROLES.join(", ")
        )));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| AuthError::Config(e.to_string()))?
        .as_secs();
    let claims = json!({
        "sub": name,
        "scope": format!("ferrum:{role}"),
        "iat": now,
        "exp": now + hours.clamp(1, 24) * 3600,
    });
    Ok(encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes())?,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_secret_and_an_unknown_role_are_refused() {
        assert!(local_token("short", "ada", "collector", 1).is_err());
        assert!(local_token(&"x".repeat(32), "ada", "root", 1).is_err());
        let token = local_token(&"x".repeat(32), "ada", "collector", 1).unwrap();
        assert_eq!(token.split('.').count(), 3);
    }
}
