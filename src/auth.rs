use std::collections::HashMap;

use anyhow::{bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};

/// Credentials shared by the SOCKS5 (RFC 1929) and HTTP proxy (Basic,
/// RFC 7617 / RFC 9110 Section 11.7) authentication steps.
#[derive(Debug, Clone)]
pub struct Authenticator {
    users: HashMap<String, String>,
}

impl Authenticator {
    /// Build users from an iterator of `(username, password)` pairs.
    pub fn from_pairs<I>(pairs: I) -> anyhow::Result<Self>
    where
        I: IntoIterator<Item = (String, String)>,
    {
        let mut users = HashMap::new();
        for (username, password) in pairs {
            insert_user(&mut users, &username, &password)?;
        }
        if users.is_empty() {
            bail!("no users configured");
        }
        Ok(Self { users })
    }

    pub fn user_count(&self) -> usize {
        self.users.len()
    }

    /// Verify a username/password pair, comparing password bytes in constant
    /// time.
    pub fn verify(&self, username: &str, password: &str) -> bool {
        match self.users.get(username) {
            Some(expected) => constant_time_eq(expected.as_bytes(), password.as_bytes()),
            None => false,
        }
    }

    /// Verify an HTTP `Proxy-Authorization: Basic ...` header field
    /// (RFC 9110 Section 11.7.2, RFC 7617).
    pub fn verify_basic(&self, headers: &http::HeaderMap) -> bool {
        let mut values = headers.get_all(http::header::PROXY_AUTHORIZATION).iter();
        let Some(value) = values.next() else {
            return false;
        };
        if values.next().is_some() {
            return false;
        }
        let Ok(value) = value.to_str() else {
            return false;
        };

        let Some((scheme, credentials)) = value.split_once(' ') else {
            return false;
        };
        if !scheme.eq_ignore_ascii_case("Basic") {
            return false;
        }
        let credentials = credentials.trim();
        if credentials.is_empty() {
            return false;
        }

        let decoded = STANDARD
            .decode(credentials)
            .or_else(|_| STANDARD_NO_PAD.decode(credentials));
        let Ok(decoded) = decoded else {
            return false;
        };
        let Ok(decoded) = std::str::from_utf8(&decoded) else {
            return false;
        };
        let Some((username, password)) = decoded.split_once(':') else {
            return false;
        };

        self.verify(username, password)
    }
}

fn insert_user(
    users: &mut HashMap<String, String>,
    username: &str,
    password: &str,
) -> anyhow::Result<()> {
    ensure!(!username.is_empty(), "username must not be empty");
    ensure!(!username.contains(':'), "username must not contain ':'");
    ensure!(!password.is_empty(), "password must not be empty");
    if users
        .insert(username.to_string(), password.to_string())
        .is_some()
    {
        bail!("duplicate user {username:?}");
    }
    Ok(())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;
    use http::header::PROXY_AUTHORIZATION;

    fn auth() -> Authenticator {
        let mut users = HashMap::new();
        users.insert("alice".to_string(), "secret".to_string());
        users.insert("bob".to_string(), "p:ss".to_string());
        Authenticator { users }
    }

    fn basic_header(value: &str) -> http::HeaderMap {
        let mut headers = http::HeaderMap::new();
        headers.insert(PROXY_AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn verifies_username_and_password() {
        let auth = auth();
        assert!(auth.verify("alice", "secret"));
        assert!(auth.verify("bob", "p:ss"));
        assert!(!auth.verify("alice", "wrong"));
        assert!(!auth.verify("alice", "secre"));
        assert!(!auth.verify("nobody", "secret"));
    }

    #[test]
    fn verifies_http_proxy_basic_credentials() {
        let auth = auth();
        let ok = format!("Basic {}", STANDARD.encode("alice:secret"));
        assert!(auth.verify_basic(&basic_header(&ok)));

        let lower = format!("basic {}", STANDARD.encode("alice:secret"));
        assert!(auth.verify_basic(&basic_header(&lower)));

        let colon_password = format!("Basic {}", STANDARD.encode("bob:p:ss"));
        assert!(auth.verify_basic(&basic_header(&colon_password)));

        let wrong = format!("Basic {}", STANDARD.encode("alice:wrong"));
        assert!(!auth.verify_basic(&basic_header(&wrong)));
        assert!(!auth.verify_basic(&basic_header("Bearer abc")));
        assert!(!auth.verify_basic(&basic_header("Basic !!!")));
        assert!(!auth.verify_basic(&http::HeaderMap::new()));
    }

    #[test]
    fn rejects_multiple_proxy_authorization_headers() {
        let ok = format!("Basic {}", STANDARD.encode("alice:secret"));
        let mut headers = http::HeaderMap::new();
        headers.append(PROXY_AUTHORIZATION, HeaderValue::from_str(&ok).unwrap());
        headers.append(PROXY_AUTHORIZATION, HeaderValue::from_str(&ok).unwrap());
        assert!(!auth().verify_basic(&headers));
    }

    #[test]
    fn builds_authenticator_from_inline_pairs() {
        let auth = Authenticator::from_pairs([
            ("alice".to_string(), "secret".to_string()),
            ("bob".to_string(), "p:ss".to_string()),
        ])
        .unwrap();
        assert_eq!(auth.user_count(), 2);
        assert!(auth.verify("alice", "secret"));
        assert!(auth.verify("bob", "p:ss"));
        assert!(!auth.verify("alice", "p:ss"));

        let special = Authenticator::from_pairs([(
            "special".to_string(),
            "p@ss:w0rd!#$%&*()[]{}".to_string(),
        )])
        .unwrap();
        assert!(special.verify("special", "p@ss:w0rd!#$%&*()[]{}"));
        let header = basic_header(&format!(
            "Basic {}",
            STANDARD.encode("special:p@ss:w0rd!#$%&*()[]{}")
        ));
        assert!(special.verify_basic(&header));

        assert!(
            Authenticator::from_pairs([
                ("alice".to_string(), "one".to_string()),
                ("alice".to_string(), "two".to_string()),
            ])
            .is_err()
        );
        assert!(Authenticator::from_pairs([("a:b".to_string(), "secret".to_string())]).is_err());
        assert!(Authenticator::from_pairs(Vec::<(String, String)>::new()).is_err());
    }
}
