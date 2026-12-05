//! Phase 8: in-app scheduler. Goal 3 is "ad-hoc and scheduled operations in
//! one fat image" - and per the homelab rule schedules never live as cron
//! jobs on the host, they live inside the serving process.
//! Cron-like 5-field spec (minute hour dom month dow) evaluated in local time.

use serde_json::Value;
use time::OffsetDateTime;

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

    pub fn from_json(v: &Value) -> Result<Schedule, String> {
        let spec = v
            .get("spec")
            .and_then(Value::as_str)
            .ok_or("spec must be a string")?;
        Cron::parse(spec)?; // validate on load too
        Ok(Schedule {
            id: v.get("id").and_then(Value::as_u64).unwrap_or(0),
            name: v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            spec: spec.to_string(),
            options: v
                .get("options")
                .cloned()
                .unwrap_or_else(|| Value::Object(Default::default())),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            last_fire: v.get("last_fire").and_then(Value::as_i64).unwrap_or(0),
        })
    }
}

pub fn load(path: &str) -> Vec<Schedule> {
    match std::fs::read_to_string(path) {
        Ok(s) => match serde_json::from_str::<Value>(&s) {
            Ok(v) => v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|e| Schedule::from_json(e).ok())
                        .collect()
                })
                .unwrap_or_default(),
            Err(_) => vec![],
        },
        Err(_) => vec![],
    }
}

pub fn save(path: &str, list: &[Schedule]) -> std::io::Result<()> {
    let items: Vec<Value> = list.iter().map(|s| s.to_json()).collect();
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
        }];
        save(&p, &list).unwrap();
        let got = load(&p);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "nightly");
        assert_eq!(got[0].options["dry"], true);
        assert_eq!(got[0].last_fire, 123);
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
        }];
        save(&p, &list).unwrap();
        save(&p, &list).unwrap(); // rename over an existing file keeps the tmp mode
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "schedule file must not be group/world readable"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
