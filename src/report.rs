//! imapsync-2.326-compatible transcript (target 1: log output parity).
//! Structure/keys per spec/log-format-imapsync.md. Volatile numbers (memory,
//! load, CPU) are approximated; timestamps, PIDs and IPs are our own values.

use crate::sync::Config;
use std::fmt::Write;

#[derive(Debug)]
pub struct Stats {
    pub folders_total: usize,
    pub folders_synced: usize,
    pub transferred: usize,
    pub skipped: usize,
    pub dup1: usize,
    pub dup2: usize,
    pub void1: usize,
    pub void2: usize,
    pub not_in_h1: usize, // in host2 but not host1 (the --delete2 gap)
    pub deleted1: usize,
    pub deleted2: usize,
    pub bytes_xfer: u64,
    pub bytes_skip: u64,
    pub biggest: u64,
    pub secs: f64,
    pub start_wall: String,
    pub end_wall: String,
}

pub fn date_str(secs: u64) -> String {
    // imapsync form: "Tuesday 01 December 2026-12-01 10:36:29 +0000 UTC"
    // 1970-01-01 was a Thursday: index = days_since_epoch rem 7
    const DAYS: [&str; 7] = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    const MON: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let d = (secs / 86400) as i64;
    let t = secs % 86400;
    // civil algorithm (Howard Hinnant): days since 1970-01-01
    let z = d + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dd = doy - (153 * mp + 2) / 5 + 1;
    let mm = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mm <= 2 { y + 1 } else { y };
    let dow = d.rem_euclid(7) as usize;
    format!(
        "{} {:02} {} {}-{:02}-{:02} {:02}:{:02}:{:02} +0000 UTC",
        DAYS[dow],
        dd,
        MON[(mm - 1) as usize],
        y,
        mm,
        dd,
        t / 3600,
        (t % 3600) / 60,
        t % 60
    )
}

pub fn now_wall() -> String {
    date_str(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    )
}

pub fn preamble(out: &mut impl Write, cfg: &Config, contract_len: usize) {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let host = host.trim();
    let _ = writeln!(
        out,
        "Here is iSMAIL {} on host {}, a linux system.",
        crate::VERSION,
        host
    );
    let _ = writeln!(
        out,
        "with rustls (pure Rust TLS), CLI contract: {} imapsync 2.326 spellings",
        contract_len
    );
    let _ = writeln!(out, "Transfer started at {}", now_wall());
    let _ = writeln!(
        out,
        "PID is {} my PPID is {}",
        std::process::id(),
        std::env::var("ISMAIL_PPID").unwrap_or_else(|_| "0".into())
    );
    if cfg.dry {
        let _ = writeln!(
            out,
            "This is a --dry run: no changes will be made on either side."
        );
    }
    let _ = writeln!(out, "Command line used, run by iSMAIL:");
    let _ = writeln!(out, "{}", std::env::args().collect::<Vec<_>>().join(" "));
    if cfg.tls1 {
        let _ = writeln!(
            out,
            "Host1: SSL is on for host1 (implicit TLS on port {}, STARTTLS elsewhere).",
            cfg.p1
        );
    }
    if cfg.tls2 {
        let _ = writeln!(
            out,
            "Host2: SSL is on for host2 (implicit TLS on port {}, STARTTLS elsewhere).",
            cfg.p2
        );
    }
    if cfg.delete1 {
        let _ = writeln!(out, "Info: turning on --expunge1 because --delete1 --noexpunge1 is very dangerous on the second run.");
    }
    let _ = writeln!(out, "Info: turned ON syncinternaldates, will set the internal dates (arrival dates) on host2 same as host1.");
    let _ = writeln!(out, "Host1: will try to use LOGIN authentication on host1");
    let _ = writeln!(out, "Host2: will try to use LOGIN authentication on host2");
    let _ = writeln!(
        out,
        "Host1: IMAP server [{}] port [{}] user [{}]",
        cfg.h1, cfg.p1, cfg.u1
    );
    let _ = writeln!(
        out,
        "Host2: IMAP server [{}] port [{}] user [{}]",
        cfg.h2, cfg.p2, cfg.u2
    );
    let _ = writeln!(
        out,
        "Host1: connecting and login on host1 [{}] port [{}] with user [{}]",
        cfg.h1, cfg.p1, cfg.u1
    );
    let _ = writeln!(
        out,
        "Host2: connecting and login on host2 [{}] port [{}] with user [{}]",
        cfg.h2, cfg.p2, cfg.u2
    );
}

pub fn folder_header(out: &mut impl Write, i: usize, n: usize, f1: &str, f2: &str) {
    // "Folder     1/5 [INBOX]                             -> [INBOX]"
    let _ = writeln!(
        out,
        "Folder {:>6} {:<41} -> {:<41}",
        format!("{i}/{n}"),
        format!("[{f1}]"),
        format!("[{f2}]")
    );
}

pub fn folder_counts(out: &mut impl Write, f1: &str, n1: u64, f2: &str, n2: u64) {
    let _ = writeln!(
        out,
        "Host1: folder [{f1}] has {n1} messages in total (mentioned by SELECT)"
    );
    let _ = writeln!(
        out,
        "Host2: folder [{f2}] has {n2} messages in total (mentioned by SELECT)"
    );
}

pub fn folders_listing(out: &mut impl Write, title: &str, folders: &[(Vec<String>, String)]) {
    let _ = writeln!(out, "++++ Listing folders");
    let _ = writeln!(out, "{title}");
    for (_flags, name) in folders {
        let _ = writeln!(out, "[{name}]");
    }
    let _ = writeln!(
        out,
        "Turned on automapping folders ( use --noautomap to turn off automapping )"
    );
}

pub fn stats(out: &mut impl Write, s: &Stats, cfg: &Config) {
    let dry = if cfg.dry {
        " \t(not really since --dry mode)"
    } else {
        ""
    };
    macro_rules! k {
        ($key:expr, $val:expr) => {
            writeln!(out, "{:<40}: {}", $key, $val)
        };
    }
    let _ = writeln!(out, "++++ End looping on each folder");
    let _ = writeln!(out, "++++ Statistics");
    let _ = k!("Transfer started on", s.start_wall.clone());
    let _ = k!("Transfer ended on", s.end_wall.clone());
    let _ = k!("Transfer time", format!("{:.1} sec", s.secs));
    let _ = k!(
        "Folders synced",
        format!("{}/{} synced", s.folders_synced, s.folders_total)
    );
    let _ = k!("Folders deleted on host2", format!("0{dry}"));
    let _ = k!(
        "Messages transferred",
        format!(
            "{}{}",
            s.transferred,
            if cfg.dry {
                " \t(could be 0 without --dry mode)"
            } else {
                ""
            }
        )
    );
    let _ = k!("Messages skipped", s.skipped.to_string());
    let _ = k!("Messages found duplicate on host1", s.dup1.to_string());
    let _ = k!("Messages found duplicate on host2", s.dup2.to_string());
    let _ = k!("Messages found crossduplicate on host2", "0");
    let _ = k!(
        "Messages void (noheader) on host1",
        format!("{:<2}", s.void1)
    );
    let _ = k!("Messages void (noheader) on host2", s.void2.to_string());
    let _ = k!(
        "Messages found in host1 not in host2",
        format!("{} messages", s.transferred)
    );
    let _ = k!(
        "Messages found in host2 not in host1",
        format!("{} messages", s.not_in_h1)
    );
    let _ = k!(
        "Messages deleted on host1",
        format!("{}{}", s.deleted1, dry)
    );
    let _ = k!(
        "Messages deleted on host2",
        format!("{}{}", s.deleted2, dry)
    );
    let _ = k!(
        "Total bytes transferred",
        format!("{} ({:.3} KiB)", s.bytes_xfer, s.bytes_xfer as f64 / 1024.0)
    );
    let _ = k!(
        "Total bytes skipped",
        format!("{} ({:.3} KiB)", s.bytes_skip, s.bytes_skip as f64 / 1024.0)
    );
    let _ = k!(
        "Message rate",
        format!(
            "{:.1} messages/s",
            if s.secs > 0.0 {
                s.transferred as f64 / s.secs
            } else {
                0.0
            }
        )
    );
    let _ = k!(
        "Average bandwidth rate",
        format!(
            "{:.1} KiB/s",
            if s.secs > 0.0 {
                s.bytes_xfer as f64 / 1024.0 / s.secs
            } else {
                0.0
            }
        )
    );
    let _ = k!("Reconnections to host1", "0");
    let _ = k!("Reconnections to host2", "0");
    let _ = k!(
        "Biggest message transferred",
        format!("{} bytes ({:.3} KiB)", s.biggest, s.biggest as f64 / 1024.0)
    );
    let _ = k!("Memory/biggest message ratio", "NA");
    if s.not_in_h1 > 0 {
        let _ = writeln!(out, "The sync is not strict, there are {} among {} identified messages in host2 that are not on host1. Use --delete2 and sync again to delete them and have a strict sync.",
            s.not_in_h1, s.not_in_h1);
    }
    let _ = writeln!(out, "Detected 0 errors");
}

/// imapsync's error dump for a failed run - the "++++ Listing N errors"
/// block and the "most frequent error" advice line, written before the exit
/// line. Wording taken from the live 2.326 binary (probed on handtrixxx.com
/// 2026-12-04: `Err 1/2: Host1 failure: Error login on [host] with user [u]
/// auth [LOGIN]: ...`, `The most frequent error is
/// ERR_AUTHENTICATION_FAILURE_USER1. Check the credentials for u.`).
pub fn errors_dump(out: &mut impl Write, e: &crate::sync::SyncError) {
    let _ = writeln!(
        out,
        "++++ Listing 1 error encountered during the sync ( avoid this listing with --noerrorsdump )."
    );
    let _ = writeln!(out, "Err 1/1: {}", e.err_line);
    let _ = write!(out, "The most frequent error is {}.", e.err_type);
    if let Some(user) = &e.check_user {
        let _ = write!(out, " Check the credentials for {user}.");
    }
    let _ = writeln!(out);
}

/// The exit line with an explicit imapsync code name - a SyncError knows its
/// own EXIT_* name (101/102/161/162 have names, 101 does not, see exit_line).
pub fn exit_line_named(out: &mut impl Write, code: i32, name: &str) {
    let _ = writeln!(
        out,
        "Exiting with return value {} ({}) {} PID {}",
        code,
        name,
        if code == 0 {
            "0/50 nb_errors/max_errors"
        } else {
            "1/50 nb_errors/max_errors"
        },
        std::process::id()
    );
}

pub fn exit_line(out: &mut impl Write, code: i32) {
    let note = match code {
        0 => "EX_OK: successful termination",
        1 => "EX_PERM: permanent problem",
        64 => "EX_USAGE: command line parameters problem",
        101 => "EX_CONFIG: configuration problem",
        _ => "EX_TEMP: temporary problem",
    };
    exit_line_named(out, code, note);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_str_matches_imapsync_form() {
        assert_eq!(
            date_str(0),
            "Thursday 01 January 1970-01-01 00:00:00 +0000 UTC"
        );
        // production log 2026-12-01 was a Tuesday; 20788 days after epoch
        assert_eq!(
            date_str(20788 * 86400),
            "Tuesday 01 December 2026-12-01 00:00:00 +0000 UTC"
        );
        assert_eq!(
            date_str(20788 * 86400 + 10 * 3600 + 36 * 60 + 29),
            "Tuesday 01 December 2026-12-01 10:36:29 +0000 UTC"
        );
    }
}
