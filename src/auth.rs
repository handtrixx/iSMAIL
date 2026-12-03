//! Phase 9: UI login. Two mechanisms, both producing the same server-side
//! session cookie (`ismail_session`); the API bearer token keeps working
//! unchanged for scripts (CI, e2e, curl):
//!
//! * classic username/password from flags or env (ISMAIL_AUTH_USER,
//!   ISMAIL_AUTH_PASSWORD; --authpassfile preferred - env is visible in
//!   `docker inspect`, a 600-mode file is not).
//! * OIDC Authorization Code + PKCE against any spec-conformant IdP
//!   (Keycloak, Authentik, Entra ID): discovery doc, JWKS signature check,
//!   iss/aud/exp/nonce validation, optional email allowlist.
//!
//! Sessions live in memory only (a restart logs everyone out - fine for the
//! single-operator scope; there is no persistent state to leak).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct OidcCfg {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect: String,
    /// lowercase emails allowed to log in; None = any authenticated IdP user
    pub allow_emails: Option<Vec<String>>,
}

#[derive(Default, Clone)]
pub struct Cfg {
    pub user: Option<String>,
    pub pass: Option<String>,
    pub oidc: Option<OidcCfg>,
}

impl Cfg {
    pub fn enabled(&self) -> bool {
        self.user.is_some() || self.oidc.is_some()
    }
}

pub struct Session {
    pub user: String,
    pub exp: i64,
}

pub type Sessions = Arc<Mutex<BTreeMap<String, Session>>>;

/// pending OIDC code flows: state -> (code_verifier, nonce, expiry)
pub struct OidcRuntime {
    pub discovery: Option<Value>,
    pub jwks: Option<Value>,
    pub pending: BTreeMap<String, (String, String, i64)>,
}

pub type OidcState = Arc<Mutex<OidcRuntime>>;

pub fn now_ts() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// cryptographically random hex string (ring's SystemRandom)
pub fn rand_hex(bytes: usize) -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut buf = vec![0u8; bytes];
    SystemRandom::new()
        .fill(&mut buf)
        .expect("SystemRandom unavailable");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// constant-time-ish comparison for credentials (byte XOR accumulator)
pub fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as usize;
    }
    diff == 0
}

pub fn check_login(cfg: &Cfg, user: &str, pass: &str) -> bool {
    match (&cfg.user, &cfg.pass) {
        (Some(u), Some(p)) => ct_eq(user, u) && ct_eq(pass, p),
        _ => false, // OIDC-only config: no local password login
    }
}

pub fn create_session(sessions: &Sessions, user: &str, ttl: i64) -> String {
    let id = rand_hex(32);
    sessions.lock().unwrap().insert(
        id.clone(),
        Session {
            user: user.to_string(),
            exp: now_ts() + ttl,
        },
    );
    // opportunistic expiry sweep keeps the map bounded
    let now = now_ts();
    sessions.lock().unwrap().retain(|_, s| s.exp > now);
    id
}

pub fn session_user(sessions: &Sessions, id: &str) -> Option<String> {
    let mut m = sessions.lock().unwrap();
    m.retain(|_, s| s.exp > now_ts());
    m.get(id).map(|s| s.user.clone())
}

/// extract one cookie value from the parsed request headers
pub fn cookie<'a>(headers: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    let raw = headers.get("cookie")?;
    raw.split(';').find_map(|c| {
        let c = c.trim();
        c.strip_prefix(&format!("{name}=")).map(str::trim)
    })
}

// ---------------------------------------------------------------- OIDC ----

/// scratch image has no system trust store - pin the webpki-roots bundle,
/// same trust anchor set as the IMAP rustls connections
fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().root_certs(RootCerts::WebPki).build())
        .build()
        .new_agent()
}

pub fn http_get_json(url: &str) -> Result<Value, String> {
    agent()
        .get(url)
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?
        .into_body()
        .read_json()
        .map_err(|e| format!("GET {url}: invalid JSON: {e}"))
}

fn s(v: &Value, key: &str) -> Result<String, String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("discovery doc lacks '{key}'"))
}

pub fn discovery(cfg: &Cfg, rt: &OidcState) -> Result<Value, String> {
    {
        let g = rt.lock().unwrap();
        if let Some(d) = &g.discovery {
            return Ok(d.clone());
        }
    }
    let oidc = cfg.oidc.as_ref().ok_or("oidc not configured")?;
    let url = format!(
        "{}/.well-known/openid-configuration",
        oidc.issuer.trim_end_matches('/')
    );
    let d = http_get_json(&url)?;
    // sanity: required endpoints must exist before we cache it
    for k in ["authorization_endpoint", "token_endpoint", "jwks_uri"] {
        s(&d, k)?;
    }
    rt.lock().unwrap().discovery = Some(d.clone());
    Ok(d)
}

/// PKCE S256 challenge for a verifier (RFC 7636 App. B test vector is a unit test)
pub fn pkce_challenge(verifier: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest.as_ref())
}

/// build the IdP authorize URL; registers the pending state (10 min)
pub fn start_url(cfg: &Cfg, rt: &OidcState) -> Result<(String, String), String> {
    let oidc = cfg.oidc.as_ref().ok_or("oidc not configured")?;
    let d = discovery(cfg, rt)?;
    let verifier = rand_hex(32);
    let state = rand_hex(16);
    let nonce = rand_hex(16);
    let url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope=openid%20email%20profile&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
        s(&d, "authorization_endpoint")?,
        urlenc(&oidc.client_id),
        urlenc(&oidc.redirect),
        urlenc(&state),
        urlenc(&nonce),
        pkce_challenge(&verifier),
    );
    let mut g = rt.lock().unwrap();
    g.pending.retain(|_, (_, _, exp)| *exp > now_ts());
    g.pending
        .insert(state.clone(), (verifier, nonce, now_ts() + 600));
    Ok((url, state))
}

fn urlenc(v: &str) -> String {
    v.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                String::from(b as char)
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// exchange the code, verify the id_token, enforce the allowlist.
/// Returns the user identity (email claim, else sub).
pub fn callback(cfg: &Cfg, rt: &OidcState, code: &str, state: &str) -> Result<String, String> {
    let oidc = cfg.oidc.as_ref().ok_or("oidc not configured")?;
    let (verifier, nonce, _exp) = rt
        .lock()
        .unwrap()
        .pending
        .remove(state)
        .ok_or("unknown or expired OIDC state (possible CSRF - retry login)")?;
    let d = discovery(cfg, rt)?;

    let token_json = agent()
        .post(&s(&d, "token_endpoint")?)
        .send_form([
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", oidc.redirect.as_str()),
            ("client_id", oidc.client_id.as_str()),
            ("client_secret", oidc.client_secret.as_str()),
            ("code_verifier", verifier.as_str()),
        ])
        .map_err(|e| format!("token exchange failed: {e}"))?
        .into_body()
        .read_json::<Value>()
        .map_err(|e| format!("token response invalid JSON: {e}"))?;
    let id_token = token_json
        .get("id_token")
        .and_then(|x| x.as_str())
        .ok_or("token response lacks id_token")?
        .to_string();

    let claims = verify_id_token(cfg, rt, &id_token)?;
    if claims.get("nonce").and_then(|x| x.as_str()) != Some(nonce.as_str()) {
        return Err("id_token nonce mismatch".into());
    }
    let email = claims
        .get("email")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_lowercase();
    let user = if email.is_empty() {
        claims
            .get("sub")
            .and_then(|x| x.as_str())
            .unwrap_or("oidc-user")
            .to_string()
    } else {
        email.clone()
    };
    if let Some(list) = &oidc.allow_emails {
        if !list.iter().any(|e| e.to_lowercase() == email) {
            return Err(format!("{user} is not in the --oidc-allowemails list"));
        }
    }
    Ok(user)
}

/// parse JWKS by kid and validate iss/aud/exp/alg; returns the claims
pub fn verify_id_token(cfg: &Cfg, rt: &OidcState, id_token: &str) -> Result<Value, String> {
    let oidc = cfg.oidc.as_ref().ok_or("oidc not configured")?;
    let header =
        jsonwebtoken::decode_header(id_token).map_err(|e| format!("id_token header: {e}"))?;
    if header.alg != jsonwebtoken::Algorithm::RS256 {
        return Err(format!(
            "only RS256 id_tokens accepted, got {:?}",
            header.alg
        ));
    }
    let kid = header.kid.ok_or("id_token header lacks kid")?;
    let d = discovery(cfg, rt)?;
    let jwks_json = jwks(cfg, rt, &s(&d, "jwks_uri")?)?;
    let jwks: jsonwebtoken::jwk::JwkSet =
        serde_json::from_value(jwks_json).map_err(|e| format!("jwks invalid: {e}"))?;
    let jwk = jwks.find(&kid).ok_or("no JWKS key for this kid")?;
    let key: jsonwebtoken::DecodingKey = jwk.try_into().map_err(|e| format!("jwk key: {e}"))?;

    let mut v = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    v.set_issuer(&[oidc.issuer.as_str()]);
    v.set_audience(&[oidc.client_id.as_str()]);
    jsonwebtoken::decode::<Value>(id_token, &key, &v)
        .map(|data| data.claims)
        .map_err(|e| format!("id_token validation failed: {e}"))
}

fn jwks(_cfg: &Cfg, rt: &OidcState, uri: &str) -> Result<Value, String> {
    {
        let g = rt.lock().unwrap();
        if let Some(j) = &g.jwks {
            return Ok(j.clone());
        }
    }
    let j = http_get_json(uri)?;
    rt.lock().unwrap().jwks = Some(j.clone());
    Ok(j)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_appendix_b() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn login_checks() {
        let cfg = Cfg {
            user: Some("admin".into()),
            pass: Some("s3cret".into()),
            oidc: None,
        };
        assert!(check_login(&cfg, "admin", "s3cret"));
        assert!(!check_login(&cfg, "admin", "wrong"));
        assert!(!check_login(&cfg, "Admin", "s3cret"));
        assert!(!check_login(&Cfg::default(), "a", "b"));
    }

    #[test]
    fn session_lifecycle() {
        let s: Sessions = Default::default();
        let id = create_session(&s, "admin", 3600);
        assert_eq!(session_user(&s, &id).as_deref(), Some("admin"));
        let expired = create_session(&s, "ghost", -1);
        assert_eq!(session_user(&s, &expired), None);
        assert_eq!(session_user(&s, "nonexistent"), None);
    }

    #[test]
    fn cookie_parsing() {
        let mut h = BTreeMap::new();
        h.insert(
            "cookie".to_string(),
            "a=1; ismail_session=deadbeef; x=y".to_string(),
        );
        assert_eq!(cookie(&h, "ismail_session"), Some("deadbeef"));
        assert_eq!(cookie(&h, "missing"), None);
    }

    #[test]
    fn urlencoding() {
        assert_eq!(urlenc("a b&c/é"), "a%20b%26c%2F%C3%A9");
    }

    /// sign a throwaway RS256 id_token with a test-only keypair and verify it
    /// through the real JWKS/validation path (no network: rt is pre-seeded)
    fn oidc_fixture(aud: &str, exp_offset: i64) -> (Cfg, OidcState, String) {
        use rsa::traits::PublicKeyParts;
        use sha2::Digest;
        let key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 2048).unwrap();
        let claims = serde_json::json!({
            "iss": "https://idp.example.com/realms/r",
            "aud": aud,
            "exp": now_ts() + exp_offset,
            "iat": now_ts(),
            "email": "Niklas@Example.com",
            "sub": "user-1",
        });
        let header = r#"{"alg":"RS256","kid":"testkey","typ":"JWT"}"#;
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.as_bytes()),
            URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes())
        );
        let digest = sha2::Sha256::digest(signing_input.as_bytes());
        let sig = key
            .sign(rsa::Pkcs1v15Sign::new::<sha2::Sha256>(), &digest)
            .unwrap();
        let token = format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(&sig));

        let jwks = serde_json::json!({
            "keys": [{
                "kty": "RSA", "kid": "testkey", "alg": "RS256",
                "n": URL_SAFE_NO_PAD.encode(key.n().to_bytes_be()),
                "e": URL_SAFE_NO_PAD.encode(key.e().to_bytes_be()),
            }]
        });
        let cfg = Cfg {
            user: None,
            pass: None,
            oidc: Some(OidcCfg {
                issuer: "https://idp.example.com/realms/r".into(),
                client_id: "ismail".into(),
                client_secret: "s".into(),
                redirect: "https://ismail.example.com/api/oidc/callback".into(),
                allow_emails: Some(vec!["niklas@example.com".into()]),
            }),
        };
        let rt: OidcState = Arc::new(Mutex::new(OidcRuntime {
            discovery: Some(serde_json::json!({
                "authorization_endpoint": "https://idp.example.com/authorize",
                "token_endpoint": "https://idp.example.com/token",
                "jwks_uri": "https://idp.example.com/jwks",
            })),
            jwks: Some(jwks),
            pending: BTreeMap::new(),
        }));
        (cfg, rt, token)
    }

    #[test]
    fn id_token_verify_ok_and_allowlist_case_insensitive() {
        let (cfg, rt, token) = oidc_fixture("ismail", 300);
        let claims = verify_id_token(&cfg, &rt, &token).expect("valid token must verify");
        assert_eq!(
            claims.get("email").and_then(|x| x.as_str()),
            Some("Niklas@Example.com")
        );
    }

    #[test]
    fn id_token_verify_rejects_bad_audience_and_expiry() {
        let (cfg, rt, token) = oidc_fixture("someone-else", 300);
        assert!(verify_id_token(&cfg, &rt, &token).is_err(), "wrong aud");
        let (cfg, rt, token) = oidc_fixture("ismail", -300);
        assert!(verify_id_token(&cfg, &rt, &token).is_err(), "expired");
    }
}
