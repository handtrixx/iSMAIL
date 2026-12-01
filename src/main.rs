//! iSMAIL - Rust rewrite of imapsync with 100% CLI compatibility.
//! Phases: CLI contract (done), engine core (this), XOAUTH2+presets, parity.
//! See tracker homelab/tracker#100.

mod api;
mod imap;
mod options;
mod report;
mod sched;
mod sync;

pub const VERSION: &str = "0.4.0";

const EXIT_FAIL: i32 = 1; // sync failed (imapsync: permanent failure)
const EXIT_USAGE: i32 = 64; // imapsync 2.326: unknown option -> 64 (verified live)
const EXIT_CONFIG: i32 = 101; // imapsync 2.326: missing credentials -> 101 (verified live)

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();

    // iSMAIL extensions (imapsync would exit 64 on these - they are consumed
    // here before the CLI contract parser ever sees them):
    //   --serve [--listen 127.0.0.1:8120] [--apitoken T | --apitokenfile F]
    //          [--schedulefile schedules.json]
    if raw.iter().any(|a| a == "--serve") {
        let get = |flag: &str| raw.iter().position(|a| a == flag).and_then(|i| raw.get(i + 1)).cloned();
        let listen = get("--listen").unwrap_or_else(|| "127.0.0.1:8120".into());
        let sched_file = get("--schedulefile").unwrap_or_else(|| "schedules.json".into());
        let token = get("--apitoken").or_else(|| {
            get("--apitokenfile").and_then(|f| std::fs::read_to_string(f).ok())
                .map(|s| s.trim().to_string())
        });
        match api::serve(&listen, token, &sched_file) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("iSMAIL: serve failed: {e}");
                std::process::exit(EXIT_CONFIG);
            }
        }
    }

    if raw.iter().any(|a| a == "--version" || a == "--modulesversion") {
        println!("iSMAIL {VERSION} (CLI contract: {} imapsync 2.326 spellings)", options::contract().len());
        std::process::exit(0);
    }
    if raw.iter().any(|a| a == "--help" || a == "--helpdebug") {
        println!(
            "iSMAIL - drop-in Rust rewrite of imapsync.\n\
             Usage: ismail --host1 H1 --user1 U1 --password1 P1 --host2 H2 --user2 U2 --password2 P2 [options]\n\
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
        } else if let Some(rest) = a.strip_prefix("--optionsfile=") {
            Some(rest.to_string())
        } else {
            None
        };
        if let Some(path) = path {
            match std::fs::read_to_string(&path) {
                Ok(s) => args.extend(options::tokenize_optionsfile(&s)),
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
    let mut out = String::new();
    let code = match sync::run(&cfg, &mut out) {
        Ok(_stats) => {
            report::exit_line(&mut out, 0);
            println!("{out}");
            0
        }
        Err(e) => {
            report::exit_line(&mut out, EXIT_FAIL);
            println!("{out}");
            eprintln!("iSMAIL: {e}");
            EXIT_FAIL
        }
    };

    // --log --logdir d --logfile f: append the transcript like imapsync's --log
    if parsed.flags.get("log").copied().unwrap_or(false) {
        if let Some(file) = parsed.values.get("logfile") {
            let dir = parsed.values.get("logdir").cloned().unwrap_or_else(|| ".".into());
            let path = std::path::Path::new(&dir).join(file);
            let stamp = format!("\n--- ismail run {} ---\n{out}\n", chrono_stub());
            if let Err(e) = append_log(&path, &stamp) {
                eprintln!("iSMAIL: cannot write logfile {}: {e}", path.display());
            }
        }
    }
    std::process::exit(code);
}

fn chrono_stub() -> String {
    // no chrono dep yet: second-resolution epoch stamp, human date comes in phase 5
    format!("{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs()).unwrap_or(0))
}

fn append_log(path: &std::path::Path, s: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(s.as_bytes())
}
