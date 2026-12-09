//! Phase 8: in-app scheduler. Goal 3 is "ad-hoc and scheduled operations in
//! one fat image" - and per the homelab rule schedules never live as cron
//! jobs on the host, they live inside the serving process.
//!
//! v0.11: schedules speak a friendly spec language (`push`, `5m`, `1h`,
//! `daily@03:00`, `weekly:sun@03:00`) that the UI offers as a select; the
//! legacy cron 5-field spec (minute hour dom month dow) is still accepted for
//! existing entries and scripts. Every time-based spec derives a cron for the
//! in-process evaluator, so there is exactly one matching path. `push` is not
//! time-based at all: the serve process watches the source INBOX with IDLE and
//! starts a run on EXISTS (the --idle1 idea, per schedule).

use serde_json::Value;
use time::OffsetDateTime;

/// Friendly schedule spec (v0.11). `Every` stores minutes (60 == "1h").
#[derive(Clone, Debug, PartialEq)]
pub enum Spec {
    /// IDLE push: run when mail arrives (no timer)
    Push,
    /// every N minutes (N in 1..=59, or whole hours as "1h".."23h")
    Every(u32),
    Daily {
        h: u32,
        m: u32,
    },
    /// dow 0..6, Sunday == 0
    Weekly {
        dow: u32,
        h: u32,
        m: u32,
    },
    /// legacy 5-field cron, kept for existing entries and the API
    Cron(String),
}

const DOW: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

impl Spec {
    pub fn parse(s: &str) -> Result<Spec, String> {
        let t = s.trim();
        if t == "push" {
            return Ok(Spec::Push);
        }
        if let Some(n) = t.strip_suffix('m') {
            let n = n.parse::<u32>().map_err(|_| format!("bad spec {s}"))?;
            if !(1..=59).contains(&n) {
                return Err(format!("minutes must be 1..59 in {s}"));
            }
            return Ok(Spec::Every(n));
        }
        if let Some(n) = t.strip_suffix('h') {
            let n = n.parse::<u32>().map_err(|_| format!("bad spec {s}"))?;
            if !(1..=23).contains(&n) {
                return Err(format!("hours must be 1..23 in {s}"));
            }
            return Ok(Spec::Every(n * 60));
        }
        if let Some(rest) = t.strip_prefix("daily") {
            let (h, m) = parse_at(rest)?;
            return Ok(Spec::Daily { h, m });
        }
        if let Some(rest) = t.strip_prefix("weekly") {
            // weekly | weekly@03:00 | weekly:sun@03:00 | weekly:3@03:00
            let rest = rest.strip_prefix(':').unwrap_or(rest);
            let (dow_s, time_s) = match rest.split_once('@') {
                Some((d, tm)) => (d, tm),
                None => (rest, ""),
            };
            let dow = match dow_s {
                "" | "sun" | "0" => 0,
                "mon" | "1" => 1,
                "tue" | "2" => 2,
                "wed" | "3" => 3,
                "thu" | "4" => 4,
                "fri" | "5" => 5,
                "sat" | "6" => 6,
                _ => return Err(format!("bad weekday in {s}")),
            };
            let (h, m) = parse_at(time_s)?;
            return Ok(Spec::Weekly { dow, h, m });
        }
        // legacy cron fallback
        Cron::parse(t)?;
        Ok(Spec::Cron(t.to_string()))
    }

    /// the cron equivalent for the in-process evaluator; None for push
    pub fn to_cron(&self) -> Option<Cron> {
        match self {
            Spec::Push => None,
            Spec::Every(m) => {
                if m % 60 == 0 {
                    Cron::parse(&format!("0 */{} * * *", m / 60)).ok()
                } else {
                    Cron::parse(&format!("*/{m} * * * *")).ok()
                }
            }
            Spec::Daily { h, m } => Cron::parse(&format!("{m} {h} * * *")).ok(),
            Spec::Weekly { dow, h, m } => Cron::parse(&format!("{m} {h} * * {dow}")).ok(),
            Spec::Cron(s) => Cron::parse(s).ok(),
        }
    }

    /// canonical string stored in schedules.json (round-trips through parse)
    pub fn canonical(&self) -> String {
        match self {
            Spec::Push => "push".into(),
            Spec::Every(m) if m % 60 == 0 && m / 60 <= 23 => format!("{}h", m / 60),
            Spec::Every(m) => format!("{m}m"),
            Spec::Daily { h, m } => format!("daily@{h:02}:{m:02}"),
            Spec::Weekly { dow, h, m } => {
                format!("weekly:{}@{h:02}:{m:02}", DOW[*dow as usize])
            }
            Spec::Cron(s) => s.clone(),
        }
    }

    /// human label for the UI (sentence case, no cron jargon)
    pub fn label(&self) -> String {
        match self {
            Spec::Push => "on push (IDLE)".into(),
            Spec::Every(m) if m % 60 == 0 && m / 60 <= 23 => format!("every {} hour(s)", m / 60),
            Spec::Every(m) => format!("every {m} minutes"),
            Spec::Daily { h, m } => format!("daily {h:02}:{m:02}"),
            Spec::Weekly { dow, h, m } => {
                format!("weekly {} {h:02}:{m:02}", DOW[*dow as usize])
            }
            Spec::Cron(s) => format!("cron {s}"),
        }
    }
}

/// "@HH:MM" suffix (empty or missing -> 03:00)
fn parse_at(rest: &str) -> Result<(u32, u32), String> {
    let rest = rest.strip_prefix('@').unwrap_or(rest);
    if rest.is_empty() {
        return Ok((3, 0));
    }
    let (h, m) = rest
        .split_once(':')
        .ok_or_else(|| format!("expected @HH:MM, got {rest}"))?;
    let h = h
        .parse::<u32>()
        .map_err(|_| format!("bad hour in {rest}"))?;
    let m = m
        .parse::<u32>()
        .map_err(|_| format!("bad minute in {rest}"))?;
    if h > 23 || m > 59 {
        return Err(format!("time out of range in {rest}"));
    }
    Ok((h, m))
}

/// Local wall-clock "now". Falls back to UTC when no timezone information
/// exists (the scratch image has no /etc/localtime) - same behavior chrono
/// had there. Compose should mount /etc/localtime or set TZ for local cron.
pub fn now_local() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

/// "YYYY-MM-DD HH:MM:SS" stamp for logs.
pub const STAMP_FMT: &[time::format_description::BorrowedFormatItem<'static>] =
    time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");

#[derive(Clone)]
pub struct Schedule {
    pub id: u64,
    pub name: String,
    pub spec: String,   // "30 2 * * *"
    pub options: Value, // same JSON body as POST /api/sync
    pub enabled: bool,
    pub last_fire: i64, // epoch-minute of last trigger (0 = never)
    /// true when the options came from an encrypted `options_enc` blob on
    /// disk; saves always re-encrypt, so plaintext only survives until the
    /// next persist (migration path + rollback compatibility)
    pub enc: bool,
}

pub struct Cron {
    min: Vec<bool>,
    hour: Vec<bool>,
    dom: Vec<bool>,
    mon: Vec<bool>,
    dow: Vec<bool>,
}

/// One cron field -> presence vector over lo..=hi. Forms: * */n a a-b a-b/n, comma lists.
fn parse_field(f: &str, lo: u32, hi: u32) -> Result<Vec<bool>, String> {
    let mut v = vec![false; (hi - lo + 1) as usize];
    for part in f.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (
                r,
                s.parse::<u32>()
                    .map_err(|_| format!("bad step in {part}"))?,
            ),
            None => (part, 1),
        };
        if step == 0 {
            return Err(format!("step 0 in {part}"));
        }
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((x, y)) = range.split_once('-') {
            (
                x.parse::<u32>().map_err(|_| format!("bad range {part}"))?,
                y.parse::<u32>().map_err(|_| format!("bad range {part}"))?,
            )
        } else {
            let n = range
                .parse::<u32>()
                .map_err(|_| format!("bad value {part}"))?;
            (n, if step > 1 { hi } else { n })
        };
        if a < lo || b > hi || a > b {
            return Err(format!("value out of range {lo}..{hi} in {part}"));
        }
        let mut i = a;
        while i <= b {
            v[(i - lo) as usize] = true;
            i += step;
        }
    }
    Ok(v)
}

impl Cron {
    pub fn parse(spec: &str) -> Result<Cron, String> {
        let fs: Vec<&str> = spec.split_whitespace().collect();
        if fs.len() != 5 {
            return Err(format!("cron spec needs 5 fields, got: {spec}"));
        }
        Ok(Cron {
            min: parse_field(fs[0], 0, 59)?,
            hour: parse_field(fs[1], 0, 23)?,
            dom: parse_field(fs[2], 1, 31)?,
            mon: parse_field(fs[3], 1, 12)?,
            dow: {
                let mut d = parse_field(fs[4], 0, 7)?;
                d[0] |= d[7]; // cron: 7 == 0 == Sunday
                d[..7].to_vec()
            },
        })
    }

    pub fn matches(&self, t: &OffsetDateTime) -> bool {
        self.min[t.minute() as usize]
            && self.hour[t.hour() as usize]
            && self.dom[t.day() as usize - 1]
            && self.mon[t.month() as usize - 1]
            && self.dow[t.weekday().number_from_sunday() as usize - 1] // time crate: Sunday is 1 -> 0..6
    }
}

impl Schedule {
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "id": self.id, "name": self.name, "spec": self.spec,
            "options": self.options, "enabled": self.enabled, "last_fire": self.last_fire,
        })
    }

    /// `key` decrypts `options_enc` blobs (v0.12 at-rest encryption); without
    /// it encrypted entries fail and legacy plaintext entries still load
    pub fn from_json(v: &Value, key: Option<&[u8]>) -> Result<Schedule, String> {
        let spec = v
            .get("spec")
            .and_then(Value::as_str)
            .ok_or("spec must be a string")?;
        Spec::parse(spec)?; // validate on load too (friendly specs + legacy cron)
        let id = v.get("id").and_then(Value::as_u64).unwrap_or(0);
        let (options, enc) = match v.get("options_enc").and_then(Value::as_str) {
            Some(blob) => {
                let key = key.ok_or("encrypted schedule options but no key")?;
                let pt = crate::vault::decrypt_blob(key, id, blob)?;
                (
                    serde_json::from_str(&pt).unwrap_or(Value::Object(Default::default())),
                    true,
                )
            }
            None => (
                v.get("options")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default())),
                false,
            ),
        };
        Ok(Schedule {
            id,
            name: v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            spec: spec.to_string(),
            options,
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            last_fire: v.get("last_fire").and_then(Value::as_i64).unwrap_or(0),
            enc,
        })
    }
}

/// load the table; encrypted entries need `key`. Returns the readable entries
/// plus how many were skipped (undecryptable or malformed) so the caller can
/// log it instead of losing them silently.
pub fn load(path: &str, key: Option<&[u8]>) -> (Vec<Schedule>, usize) {
    let Ok(s) = std::fs::read_to_string(path) else {
        return (vec![], 0);
    };
    let Ok(v) = serde_json::from_str::<Value>(&s) else {
        return (vec![], 0);
    };
    let Some(arr) = v.as_array() else {
        return (vec![], 0);
    };
    let mut ok = Vec::new();
    let mut skipped = 0;
    for e in arr {
        match Schedule::from_json(e, key) {
            Ok(s) => ok.push(s),
            Err(_) => skipped += 1,
        }
    }
    (ok, skipped)
}

/// persist the table with the options encrypted (v0.12): the file on disk
/// never carries plaintext passwords
pub fn save(path: &str, list: &[Schedule], key: &[u8]) -> std::io::Result<()> {
    let items: Vec<Value> = list
        .iter()
        .map(|s| {
            let mut j = s.to_json();
            let blob = crate::vault::encrypt_blob(key, s.id, &s.options.to_string());
            if let Some(o) = j.as_object_mut() {
                o.remove("options");
                o.insert("options_enc".into(), Value::String(blob));
            }
            j
        })
        .collect();
    let tmp = format!("{path}.tmp");
    // schedules.json holds plaintext IMAP passwords. fs::write creates the tmp
    // file with the process umask (0644) and rename carries that mode onto the
    // real file, silently undoing any tightened permissions (live incident
    // 2026-12-05: only the parent directory mode protected the file). Create
    // the tmp file as 0600 so every save keeps the secret-safe mode.
    let _ = std::fs::remove_file(&tmp); // stale tmp from an interrupted save
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp)?;
    std::io::Write::write_all(
        &mut f,
        serde_json::to_string_pretty(&items).unwrap().as_bytes(),
    )?;
    std::io::Write::flush(&mut f)?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::format_description;

    fn at(s: &str) -> OffsetDateTime {
        // build a datetime from "YYYY-MM-DDTHH:MM:SS"; cron matching only
        // reads wall-clock fields, so the offset is irrelevant here.
        time::PrimitiveDateTime::parse(
            s,
            format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]"),
        )
        .unwrap()
        .assume_utc()
    }

    #[test]
    fn cron_basics() {
        let c = Cron::parse("30 2 * * *").unwrap();
        assert!(c.matches(&at("2026-12-01T02:30:00")));
        assert!(!c.matches(&at("2026-12-01T02:31:00")));
        assert!(!c.matches(&at("2026-12-01T03:30:00")));
    }

    #[test]
    fn cron_lists_ranges_steps() {
        let c = Cron::parse("0 */6 1,15 * 1-5").unwrap();
        // 2026-12-01 is a Tuesday, day 1
        assert!(c.matches(&at("2026-12-01T06:00:00")));
        assert!(!c.matches(&at("2026-12-01T07:00:00")));
        assert!(!c.matches(&at("2026-12-02T06:00:00"))); // dom not 1/15
                                                         // Sunday as 0 and 7
        let s = Cron::parse("0 0 * * 0").unwrap();
        let sun = at("2026-12-06T00:00:00"); // a Sunday
        assert!(s.matches(&sun));
        let s7 = Cron::parse("0 0 * * 7").unwrap();
        assert!(s7.matches(&sun));
    }

    #[test]
    fn cron_rejects_bad() {
        assert!(Cron::parse("* * * *").is_err());
        assert!(Cron::parse("60 * * * *").is_err());
        assert!(Cron::parse("*/0 * * * *").is_err());
        assert!(Cron::parse("a * * * *").is_err());
    }

    #[test]
    fn spec_friendly_and_cron() {
        assert_eq!(Spec::parse("push").unwrap(), Spec::Push);
        assert_eq!(Spec::parse("5m").unwrap(), Spec::Every(5));
        assert_eq!(Spec::parse("1h").unwrap(), Spec::Every(60));
        assert_eq!(Spec::parse("daily").unwrap(), Spec::Daily { h: 3, m: 0 });
        assert_eq!(
            Spec::parse("daily@02:30").unwrap(),
            Spec::Daily { h: 2, m: 30 }
        );
        assert_eq!(
            Spec::parse("weekly:sun@03:00").unwrap(),
            Spec::Weekly { dow: 0, h: 3, m: 0 }
        );
        assert_eq!(
            Spec::parse("30 2 * * *").unwrap(),
            Spec::Cron("30 2 * * *".into())
        );
        assert!(Spec::parse("bogus").is_err());
        assert!(Spec::parse("0m").is_err());
        assert!(Spec::parse("daily@25:00").is_err());
        // canonical forms round-trip through parse
        for s in [
            "push",
            "5m",
            "1h",
            "daily@02:30",
            "weekly:sat@03:00",
            "30 2 * * *",
        ] {
            let p = Spec::parse(s).unwrap();
            assert_eq!(Spec::parse(&p.canonical()).unwrap(), p, "{s}");
        }
        // push has no cron; time specs match through their derived cron
        assert!(Spec::Push.to_cron().is_none());
        let d = Spec::parse("daily@02:30").unwrap();
        assert!(d.to_cron().unwrap().matches(&at("2026-12-01T02:30:00")));
        let e = Spec::parse("15m").unwrap();
        assert!(e.to_cron().unwrap().matches(&at("2026-12-01T00:15:00")));
        assert!(!e.to_cron().unwrap().matches(&at("2026-12-01T00:20:00")));
    }

    #[test]
    fn store_roundtrip() {
        let dir = std::env::temp_dir().join(format!("ismail-sched-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.json").to_str().unwrap().to_string();
        let list = vec![Schedule {
            id: 1,
            name: "nightly".into(),
            spec: "30 2 * * *".into(),
            options: serde_json::json!({"host1": "a", "dry": true}),
            enabled: true,
            last_fire: 123,
            enc: false,
        }];
        let key = [7u8; 32];
        save(&p, &list, &key).unwrap();
        let (got, skipped) = load(&p, Some(&key));
        assert_eq!(skipped, 0);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "nightly");
        assert_eq!(got[0].options["dry"], true);
        assert_eq!(got[0].last_fire, 123);
        assert!(got[0].enc, "saves are encrypted now");
        // the file on disk carries no plaintext password
        let raw = std::fs::read_to_string(&p).unwrap();
        assert!(
            raw.contains("options_enc") && !raw.contains("\"options\""),
            "{raw}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn legacy_plaintext_loads_and_is_encrypted_on_next_save() {
        let dir = std::env::temp_dir().join(format!("ismail-sched-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.json").to_str().unwrap().to_string();
        std::fs::write(
            &p,
            r#"[{"id":9,"name":"old","spec":"push","options":{"password1":"hunter2"},"enabled":true,"last_fire":0}]"#,
        )
        .unwrap();
        let (got, skipped) = load(&p, None);
        assert_eq!((got.len(), skipped), (1, 0));
        assert!(!got[0].enc, "legacy plaintext entry");
        assert_eq!(got[0].options["password1"], "hunter2");
        // without a key an encrypted file is skipped, not silently dropped
        let key = [3u8; 32];
        save(&p, &got, &key).unwrap();
        let (got2, skipped2) = load(&p, None);
        assert_eq!((got2.len(), skipped2), (0, 1));
        let (got3, _) = load(&p, Some(&key));
        assert_eq!(got3.len(), 1);
        assert!(got3[0].enc);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn save_uses_secret_file_mode() {
        // plaintext passwords in the file -> never group/world readable,
        // even after a rename-based rewrite (tmp-file mode carries over)
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ismail-sched-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.json").to_str().unwrap().to_string();
        let list = vec![Schedule {
            id: 1,
            name: "nightly".into(),
            spec: "30 2 * * *".into(),
            options: serde_json::json!({"host1": "a", "dry": true}),
            enabled: true,
            last_fire: 0,
            enc: false,
        }];
        let key = [5u8; 32];
        save(&p, &list, &key).unwrap();
        save(&p, &list, &key).unwrap(); // rename over an existing file keeps the tmp mode
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "schedule file must not be group/world readable"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
