//! iSMAIL - Rust rewrite of imapsync with 100% CLI compatibility, plus
//! iSMAIL extensions: --serve (web API + UI + in-app scheduler).
//! Story homelab/tracker#100 (closed), follow-ups #101.
//! Task runner: ./run at the repo root (same commands as .gitea/workflows/ci.yml).

mod api;
mod auth;
mod imap;
mod options;
mod report;
mod sched;
mod settings;
mod sync;
mod vault;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const EXIT_FAIL: i32 = 1; // sync failed (imapsync: permanent failure)
const EXIT_USAGE: i32 = 64; // imapsync 2.326: unknown option -> 64 (verified live)
const EXIT_CONFIG: i32 = 101; // imapsync 2.326: missing credentials -> 101 (verified live)

fn main() {
    // TLS provider: pin aws-lc-rs as the process default so the hybrid
    // post-quantum key exchange X25519MLKEM768 (ML-KEM-768 + X25519) is
    // offered. rustls would auto-pick from crate features (we enable only
    // aws_lc_rs; ureq pulls rustls without a provider feature), but an
    // explicit install keeps that deterministic if the graph ever changes.
    // Servers without the hybrid group fall back to classical X25519.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut raw: Vec<String> = std::env::args().skip(1).collect();

    // iSMAIL extensions (imapsync would exit 64 on these - they are consumed
    // here before the CLI contract parser ever sees them):
    //   --serve [--listen 127.0.0.1:8120] [--apitoken T | --apitokenfile F]
    //          [--schedulefile schedules.json]
    //          [--authuser U --authpassfile F]           (UI login: classic)
    //          [--oidc-issuer URL --oidc-clientid ID --oidc-clientsecretfile F
    //           --oidc-redirect URL [--oidc-allowemails a,b]]   (UI login: OIDC)
    //   --idle1  RFC 2177 push mode: sync, then wait for EXISTS on the source
    //          INBOX instead of running on a schedule
    let idle1 = raw.iter().any(|a| a == "--idle1");
    raw.retain(|a| a != "--idle1");
    if raw.iter().any(|a| a == "--serve") {
        let get = |flag: &str| {
            raw.iter()
                .position(|a| a == flag)
                .and_then(|i| raw.get(i + 1))
                .cloned()
        };
        let listen = get("--listen").unwrap_or_else(|| "127.0.0.1:8120".into());
        let sched_file = get("--schedulefile").unwrap_or_else(|| "schedules.json".into());
        let settings_file = get("--settingsfile").unwrap_or_else(|| "settings.json".into());
        let token = get("--apitoken").or_else(|| {
            get("--apitokenfile")
                .and_then(|f| std::fs::read_to_string(f).ok())
                .map(|s| s.trim().to_string())
        });
        // UI login (v0.7): classic creds (flag/file preferred over env, env is
        // visible in `docker inspect`) and/or OIDC (Keycloak/Authentik/Entra).
        let user = get("--authuser").or_else(|| std::env::var("ISMAIL_AUTH_USER").ok());
        let pass = get("--authpassfile")
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|s| s.trim().to_string())
            .or_else(|| std::env::var("ISMAIL_AUTH_PASSWORD").ok());
        let oidc = match (get("--oidc-issuer"), get("--oidc-clientid")) {
            (Some(issuer), Some(client_id)) => {
                let redirect = get("--oidc-redirect").unwrap_or_default();
                if redirect.is_empty() {
                    eprintln!("iSMAIL: --oidc-issuer without --oidc-redirect is ignored");
                    None
                } else {
                    Some(auth::OidcCfg {
                        client_id,
                        issuer: issuer.trim_end_matches('/').to_string(),
                        client_secret: get("--oidc-clientsecretfile")
                            .and_then(|f| std::fs::read_to_string(f).ok())
                            .map(|s| s.trim().to_string())
                            .or_else(|| std::env::var("ISMAIL_OIDC_CLIENT_SECRET").ok())
                            .unwrap_or_default(),
                        redirect,
                        allow_emails: get("--oidc-allowemails").map(|l| {
                            l.split(',')
                                .map(|e| e.trim().to_lowercase())
                                .filter(|e| !e.is_empty())
                                .collect()
                        }),
                    })
                }
            }
            _ => None,
        };
        let acfg = auth::Cfg { user, pass, oidc };
        if acfg.user.is_some() != acfg.pass.is_some() {
            eprintln!("iSMAIL: --authuser and --authpassfile must be given together");
            std::process::exit(EXIT_CONFIG);
        }
        if acfg.enabled() {
            println!(
                "UI login: {}",
                if acfg.oidc.is_some() {
                    "OIDC"
                } else {
                    "classic"
                }
            );
        }
        match api::serve(&listen, token, &sched_file, &settings_file, acfg) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("iSMAIL: serve failed: {e}");
                std::process::exit(EXIT_CONFIG);
            }
        }
    }

    if raw
        .iter()
        .any(|a| a == "--version" || a == "--modulesversion")
    {
        println!(
            "iSMAIL {VERSION} (CLI contract: {} imapsync 2.326 spellings)",
            options::contract().len()
        );
        std::process::exit(0);
    }
    if raw.iter().any(|a| a == "--help" || a == "--helpdebug") {
        println!(
            "iSMAIL - drop-in Rust rewrite of imapsync.\n\
             Usage: ismail --host1 H1 --user1 U1 --password1 P1 --host2 H2 --user2 U2 --password2 P2 [options]\n\
             iSMAIL extensions: --serve (API+UI+scheduler), --idle1 (IMAP IDLE push mode).\n\
             Full compatibility option list: see spec/flags.json (extracted from imapsync 2.326)."
        );
        std::process::exit(0);
    }

    // expand --optionsfile entries like imapsync's GetOptionsFromString
    let mut args: Vec<String> = Vec::new();
    let mut it = raw.into_iter().peekable();
    while let Some(a) = it.next() {
        let path: Option<String> = if a == "--optionsfile" {
            it.next()
        } else {
            a.strip_prefix("--optionsfile=").map(|s| s.to_string())
        };
        if let Some(path) = path {
            match std::fs::read_to_string(&path) {
                Ok(s) => {
                    args.extend(options::normalize_option_tokens(
                        options::tokenize_optionsfile(&s),
                    ));
                }
                Err(e) => {
                    eprintln!("iSMAIL: can't read optionsfile {path}: {e}");
                    std::process::exit(EXIT_CONFIG);
                }
            }
        } else {
            args.push(a);
        }
    }

    let parsed = match options::parse(&args) {
        Ok(p) => p,
        Err(options::ParseError::UnknownOption(n)) => {
            eprintln!("Unknown option: --{n}");
            eprintln!("Try: ismail --help");
            std::process::exit(EXIT_USAGE);
        }
        Err(e) => {
            eprintln!("iSMAIL: bad command line: {e:?}");
            std::process::exit(EXIT_USAGE);
        }
    };

    let missing = options::missing_credentials(&parsed);
    if !missing.is_empty() {
        eprintln!(
            "iSMAIL: critical configuration problem, some critical parameters are missing: {}",
            missing.join(" ")
        );
        std::process::exit(EXIT_CONFIG);
    }

    let cfg = sync::config_from(&parsed);

    if idle1 {
        struct Stdout;
        impl std::fmt::Write for Stdout {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                print!("{s}");
                std::io::Write::flush(&mut std::io::stdout()).map_err(|_| std::fmt::Error)
            }
        }
        // forever watcher: 2 min IDLE renew (under the ~29 min server cap), 30 s backoff
        match sync::idle_loop(
            &cfg,
            &mut Stdout,
            None,
            std::time::Duration::from_secs(120),
            std::time::Duration::from_secs(30),
        ) {
            Ok(_) => std::process::exit(0),
            Err(e) => {
                eprintln!("iSMAIL: {e}");
                std::process::exit(EXIT_FAIL);
            }
        }
    }

    let mut out = String::new();
    let code = match sync::run(&cfg, &mut out) {
        Ok(_stats) => {
            report::exit_line(&mut out, 0);
            println!("{out}");
            0
        }
        Err(e) => {
            // imapsync parity: the error dump, the class-specific exit code
            // (101/102 connect, 161/162 auth) and its EXIT_* name
            report::errors_dump(&mut out, &e);
            report::exit_line_named(&mut out, e.code, e.name);
            println!("{out}");
            eprintln!("iSMAIL: {}", e.msg);
            e.code
        }
    };

    // --log --logdir d --logfile f: append the transcript like imapsync's --log
    if parsed.flags.get("log").copied().unwrap_or(false) {
        if let Some(file) = parsed.values.get("logfile") {
            let dir = parsed
                .values
                .get("logdir")
                .cloned()
                .unwrap_or_else(|| ".".into());
            let path = std::path::Path::new(&dir).join(file);
            let stamp = format!(
                "\n--- ismail run {} ---\n{out}\n",
                sched::now_local()
                    .format(sched::STAMP_FMT)
                    .unwrap_or_default()
            );
            if let Err(e) = append_log(&path, &stamp) {
                eprintln!("iSMAIL: cannot write logfile {}: {e}", path.display());
            }
        }
    }
    std::process::exit(code);
}

fn append_log(path: &std::path::Path, s: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    f.write_all(s.as_bytes())
}
