//! iSMAIL - Rust rewrite of imapsync with 100% CLI compatibility.
//! Phase 1: CLI contract (parse + exit codes). The sync engine lands in later
//! phases (see tracker homelab/tracker#100). Until then a fully valid sync
//! invocation exits 1 (permanent failure in imapsync semantics), never 0.

mod options;

const EXIT_OK: i32 = 0;
const EXIT_NOT_IMPLEMENTED: i32 = 1;
const EXIT_USAGE: i32 = 64; // imapsync 2.326: unknown option -> 64 (verified live)
const EXIT_CONFIG: i32 = 101; // imapsync 2.326: missing credentials -> 101 (verified live)

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();

    if raw.iter().any(|a| a == "--version" || a == "--modulesversion") {
        println!("iSMAIL 0.1.0 (CLI contract: {} imapsync 2.326 spellings)", options::contract().len());
        std::process::exit(EXIT_OK);
    }
    if raw.iter().any(|a| a == "--help" || a == "--helpdebug") {
        println!(
            "iSMAIL - drop-in Rust rewrite of imapsync.\n\
             Usage: ismail --host1 H1 --user1 U1 --password1 P1 --host2 H2 --user2 U2 --password2 P2 [options]\n\
             Full compatibility option list: see spec/flags.json (extracted from imapsync 2.326)."
        );
        std::process::exit(EXIT_OK);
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

    println!(
        "iSMAIL: command line accepted ({} value options, {} list options, {} flags).",
        parsed.values.len(),
        parsed.lists.len(),
        parsed.flags.len()
    );
    println!("iSMAIL: sync engine not implemented yet - see homelab/tracker#100 (phases: engine, XOAUTH2, parity).");
    std::process::exit(EXIT_NOT_IMPLEMENTED);
}
