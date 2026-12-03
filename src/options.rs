//! imapsync CLI compatibility layer.
//!
//! The accepted option set is generated data, not hand-typed: `spec/flags.json`
//! was extracted from the live production binary imapsync 2.326
//! (GetOptions spec hash + `--help` output; see spec/ dir). Semantics mirrored
//! from Getopt::Long:
//!   - long options only, `--name value` or `--name=value`
//!   - `!` options accept `--name` and `--noname`
//!   - `s@`/array options accumulate on repetition (`--exclude a --exclude b`)
//!   - unknown option  -> exit 64  (verified live: imapsync --bogusflag -> 64)
//!   - config error    -> exit 101 (verified live: missing credentials -> 101)

use std::collections::HashMap;

pub const FLAGS_JSON: &str = include_str!("../spec/flags.json");

#[derive(Debug, Clone)]
pub struct FlagSpec {
    pub ftype: String, // str | int | flo | flag
    pub multi: bool,
    pub negates: Option<String>,
}

pub fn contract() -> HashMap<String, FlagSpec> {
    let v: serde_json::Value =
        serde_json::from_str(FLAGS_JSON).expect("spec/flags.json must be valid JSON");
    let mut out = HashMap::new();
    for (name, o) in v.as_object().expect("flags.json is an object") {
        out.insert(
            name.clone(),
            FlagSpec {
                ftype: o["type"].as_str().unwrap_or("str").to_string(),
                multi: o["multi"].as_bool().unwrap_or(false),
                negates: o
                    .get("negates")
                    .and_then(|n| n.as_str())
                    .map(str::to_string),
            },
        );
    }
    out
}

#[derive(Debug)]
pub enum ParseError {
    UnknownOption(String),
    // payloads carry the offending flag for error reporting (shown via Debug)
    #[allow(dead_code)]
    NeedsValue(String),
    #[allow(dead_code)]
    BadValue(String, String),
}

#[derive(Debug, Default)]
pub struct Parsed {
    /// single-value options: name -> value (last wins, like Perl scalar assignment)
    pub values: HashMap<String, String>,
    /// multi options: name -> all values in order
    pub lists: HashMap<String, Vec<String>>,
    /// boolean flags that were set positively or negatively
    pub flags: HashMap<String, bool>,
}

pub fn tokenize_optionsfile(s: &str) -> Vec<String> {
    // imapsync re-parses --optionsfile content with GetOptionsFromString:
    // whitespace-split with double-quote grouping (quotes stripped).
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut has = false;
    for c in s.chars() {
        match c {
            '"' => in_q = !in_q,
            c if c.is_whitespace() && !in_q => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            _ => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

/// GetOptionsFromString accepts bare `key=value` tokens; parse() only knows
/// `--key=value`. Prefix expanded optionsfile tokens (parity bug found live
/// on the dry stack 2026-12-03: bare tokens were silently skipped -> exit 101).
pub fn normalize_option_tokens(tokens: Vec<String>) -> Vec<String> {
    tokens
        .into_iter()
        .map(|t| {
            if t.starts_with("--") {
                t
            } else {
                format!("--{t}")
            }
        })
        .collect()
}

fn is_value_ok(spec: &FlagSpec, v: &str) -> bool {
    match spec.ftype.as_str() {
        "int" => v.parse::<i64>().is_ok(),
        "flo" => v.parse::<f64>().is_ok(),
        _ => true,
    }
}

pub fn parse(args: &[String]) -> Result<Parsed, ParseError> {
    let contract = contract();
    let mut p = Parsed::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if !a.starts_with("--") {
            // imapsync silently ignores stray non-option args in GetOptions
            // pass-through mode? It warns. We keep them out for now (documented).
            i += 1;
            continue;
        }
        let (name, inline) = match a[2..].split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (a[2..].to_string(), None),
        };
        let spec = contract.get(&name);
        match spec {
            None => return Err(ParseError::UnknownOption(name)),
            Some(s) => {
                if s.ftype == "flag" {
                    let val = if s.negates.is_some() || name.starts_with("no") {
                        // explicitly registered spelling decides the polarity
                        s.negates.as_ref().map(|_| false).unwrap_or(true)
                    } else {
                        true
                    };
                    let key = s.negates.clone().unwrap_or_else(|| name.clone());
                    p.flags.insert(key, val);
                } else {
                    let val = match inline {
                        Some(v) => v,
                        None => {
                            i += 1;
                            match args.get(i) {
                                Some(v) => v.clone(),
                                None => return Err(ParseError::NeedsValue(name)),
                            }
                        }
                    };
                    if !is_value_ok(s, &val) {
                        return Err(ParseError::BadValue(name, val));
                    }
                    if s.multi {
                        p.lists.entry(name).or_default().push(val);
                    } else {
                        p.values.insert(name, val);
                    }
                }
            }
        }
        i += 1;
    }
    Ok(p)
}

/// Exit 101 conditions we can already check: the six credential values, with
/// passfile and IMAPSYNC_PASSWORD* env fallbacks like imapsync.
pub fn missing_credentials(p: &Parsed) -> Vec<String> {
    let mut missing = Vec::new();
    for side in ["1", "2"] {
        let host = p.values.get(&format!("host{side}"));
        let user = p.values.get(&format!("user{side}"));
        let pass = p
            .values
            .get(&format!("password{side}"))
            .cloned()
            .or_else(|| std::env::var(format!("IMAPSYNC_PASSWORD{side}")).ok())
            .or_else(|| {
                p.values
                    .get(&format!("passfile{side}"))
                    .and_then(|f| std::fs::read_to_string(f).ok())
                    .map(|s| s.lines().next().unwrap_or("").to_string())
            });
        // authuser/authpass flows also satisfy the credential need upstream;
        // phase 1 keeps the plain six-value check.
        if host.is_none() {
            missing.push(format!("host{side}"));
        }
        if user.is_none() {
            missing.push(format!("user{side}"));
        }
        if pass.is_none()
            && !p.values.contains_key(&format!("authuser{side}"))
            && !p.values.contains_key(&format!("oauthaccesstoken{side}"))
        {
            missing.push(format!("password{side}"));
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn contract_loaded() {
        let c = contract();
        assert!(c.len() >= 300, "contract too small: {}", c.len());
        for must in [
            "host1",
            "user1",
            "password1",
            "ssl1",
            "delete1",
            "gmail1",
            "nofoldersizes",
            "authmech1",
            "regextrans2",
            "subscribeall",
        ] {
            assert!(c.contains_key(must), "missing {must}");
        }
    }

    #[test]
    fn prod_gmail_line_parses() {
        let p = parse(&v(&[
            "--host1",
            "imap.gmail.com",
            "--user1",
            "n@example.com",
            "--password1",
            "x",
            "--ssl1",
            "--host2",
            "stalwart",
            "--user2",
            "mail@example.com",
            "--password2",
            "y",
            "--ssl2",
            "--delete1",
            "--gmail1",
            "--noreleasecheck",
            "--nofoldersizesatend",
            "--nofoldersizes",
            "--syncinternaldates",
            "--logdir",
            "/logs",
            "--logfile",
            "a.log",
            "--log",
        ]))
        .expect("prod line must parse");
        assert_eq!(p.values["host1"], "imap.gmail.com");
        assert!(!*p.flags.get("foldersizes").unwrap());
        assert!(p.flags.get("delete1").copied().unwrap_or(false));
        assert!(missing_credentials(&p).is_empty());
    }

    #[test]
    fn unknown_option_is_rejected() {
        match parse(&v(&["--bogusflag"])) {
            Err(ParseError::UnknownOption(n)) => assert_eq!(n, "bogusflag"),
            other => panic!("expected UnknownOption, got {other:?}"),
        }
    }

    #[test]
    fn multi_options_accumulate() {
        let p = parse(&v(&[
            "--exclude",
            "A",
            "--exclude",
            "B",
            "--regextrans2",
            "s/X/Y/",
            "--regextrans2",
            "s/P/Q/",
        ]))
        .expect("multi parse");
        assert_eq!(p.lists["exclude"], vec!["A", "B"]);
        assert_eq!(p.lists["regextrans2"].len(), 2);
    }

    #[test]
    fn negation_pairs() {
        let p = parse(&v(&["--foldersizes"])).unwrap();
        assert!(*p.flags.get("foldersizes").unwrap());
        let p = parse(&v(&["--nofoldersizes"])).unwrap();
        assert!(!*p.flags.get("foldersizes").unwrap());
    }

    #[test]
    fn int_validation() {
        assert!(parse(&v(&["--port1", "abc"])).is_err());
        assert!(parse(&v(&["--port1", "993"])).is_ok());
    }

    #[test]
    fn equals_form() {
        let p = parse(&v(&["--host1=imap.x.com"])).unwrap();
        assert_eq!(p.values["host1"], "imap.x.com");
    }

    #[test]
    fn missing_creds_reported() {
        let p = parse(&v(&["--host1", "x", "--user1", "y"])).unwrap();
        let m = missing_credentials(&p);
        assert!(m.contains(&"password1".to_string()) || m.contains(&"host2".to_string()));
    }

    #[test]
    fn optionsfile_tokenizer() {
        let t = tokenize_optionsfile("--host1 imap.x.com --password1 \"two words\"");
        assert_eq!(t, vec!["--host1", "imap.x.com", "--password1", "two words"]);
    }

    #[test]
    fn optionsfile_bare_tokens_get_dashes() {
        // GetOptionsFromString style: bare key=value and bare flags
        let t = normalize_option_tokens(tokenize_optionsfile(
            "host1=imap.x.com password1=\"two words\" dry --ssl1",
        ));
        assert_eq!(
            t,
            vec![
                "--host1=imap.x.com",
                "--password1=two words",
                "--dry",
                "--ssl1"
            ]
        );
        let p = parse(&t).unwrap();
        assert_eq!(
            p.values.get("host1").map(String::as_str),
            Some("imap.x.com")
        );
        assert_eq!(
            p.values.get("password1").map(String::as_str),
            Some("two words")
        );
        assert!(p.flags.get("dry").copied().unwrap_or(false));
        assert!(p.flags.get("ssl1").copied().unwrap_or(false));
    }
}
