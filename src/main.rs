//! iSMAIL - Rust rewrite of imapsync with 100% CLI compatibility.
//! Phases: CLI contract (done), engine core (this), XOAUTH2+presets, parity.
//! See tracker homelab/tracker#100.

mod imap;
mod options;
mod sync;

const EXIT_FAIL: i32 = 1; // sync failed (imapsync: permanent failure)
const EXIT_USAGE: i32 = 64; // imapsync 2.326: unknown option -> 64 (verified live)
const EXIT_CONFIG: i32 = 101; // imapsync 2.326: missing credentials -> 101 (verified live)

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();

    if raw.iter().any(|a| a == "--version" || a == "--modulesversion") {
        println!("iSMAIL 0.2.0 (CLI contract: {} imapsync 2.326 spellings)", options::contract().len());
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
        Ok(n) => {
            println!("{out}");
            println!("iSMAIL: sync finished, {n} message(s) copied.");
            0
        }
        Err(e) => {
            if !out.is_empty() {
                println!("{out}");
            }
            eprintln!("iSMAIL: {e}");
            EXIT_FAIL
        }
    };
    std::process::exit(code);
}
