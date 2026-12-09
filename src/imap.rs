//! Minimal sync IMAP client (the role Mail::IMAPClient plays for imapsync).
//! Pure-Rust TLS (rustls + webpki-roots): no native deps, static-friendly.

use base64::Engine as _;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub type Boxed = Box<dyn ReadWrite>;
pub trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

#[derive(Debug)]
pub struct Reply {
    pub status: String,      // OK | NO | BAD
    pub status_text: String, // full tagged line (APPENDUID etc.)
    pub lines: Vec<String>,
    pub literal: Option<Vec<u8>>, // single literal payload (FETCH/APPEND flows)
}

pub struct Imap {
    stream: Boxed,
    base: Option<TcpStream>, // kept for STARTTLS upgrade
    sock: TcpStream,         // always-available handle to the same fd (timeout control for IDLE)
    tag: u32,
    pub caps: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum IdleEvent {
    Exists,  // push: new mail (or other untagged EXISTS)
    Renew,   // wait elapsed - caller re-issues IDLE (servers time IDLE out ~29 min)
    Dropped, // server ended the session (BYE/EOF/early tagged reply)
}

pub struct FetchItem {
    // full FETCH parse surface: the sync loop uses flags/date/size/header today,
    // uid and body stay populated for the transcript and future phases
    #[allow(dead_code)]
    pub uid: u64,
    pub flags: Vec<String>,
    pub internaldate: String,
    pub size: u64,
    #[allow(dead_code)]
    pub body: Option<Vec<u8>>,
    pub header: Option<Vec<u8>>,
}

impl Imap {
    pub fn connect(host: &str, port: u16, implicit_tls: bool) -> std::io::Result<(Imap, String)> {
        let tcp = TcpStream::connect((host, port))?;
        tcp.set_read_timeout(Some(Duration::from_secs(60)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(60)))?;
        let mut im = Imap {
            stream: Box::new(tcp.try_clone()?),
            sock: tcp.try_clone()?,
            base: Some(tcp),
            tag: 0,
            caps: vec![],
        };
        if implicit_tls && port == 993 {
            im.upgrade_tls(host)?;
        }
        let greeting = im.read_line()?;
        Ok((im, greeting))
    }

    pub fn starttls_offered(&self) -> bool {
        self.caps.iter().any(|c| c.eq_ignore_ascii_case("starttls"))
    }

    pub fn starttls(&mut self, host: &str) -> std::io::Result<()> {
        let r = self.command("STARTTLS")?;
        if r.status != "OK" {
            return Err(std::io::Error::other("STARTTLS rejected"));
        }
        self.upgrade_tls(host)
    }

    pub fn upgrade_tls(&mut self, host: &str) -> std::io::Result<()> {
        let tcp = self
            .base
            .take()
            .ok_or_else(|| std::io::Error::other("connection already upgraded"))?;
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let cfg = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let dns = rustls::pki_types::ServerName::try_from(host.to_string())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
        let conn = rustls::ClientConnection::new(std::sync::Arc::new(cfg), dns)
            .map_err(std::io::Error::other)?;
        let st = rustls::StreamOwned::new(conn, tcp);
        self.stream = Box::new(st);
        Ok(())
    }

    fn read_line(&mut self) -> std::io::Result<String> {
        let mut buf = Vec::new();
        let mut b = [0u8; 1];
        while self.stream.read(&mut b)? > 0 {
            buf.push(b[0]);
            if buf.len() >= 2 && buf[buf.len() - 2] == b'\r' && buf[buf.len() - 1] == b'\n' {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&buf).trim_end().to_string())
    }

    fn read_exact_n(&mut self, n: usize) -> std::io::Result<Vec<u8>> {
        let mut out = vec![0u8; n];
        self.stream.read_exact(&mut out)?;
        Ok(out)
    }

    pub fn command(&mut self, cmd: &str) -> std::io::Result<Reply> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        if std::env::var_os("ISMAIL_DEBUG").is_some() {
            eprintln!("[{tag}>] {}", redact_secrets(cmd));
        }
        self.stream
            .write_all(format!("{tag} {cmd}\r\n").as_bytes())?;
        self.stream.flush()?;
        let r = self.collect(tag.clone());
        if std::env::var_os("ISMAIL_DEBUG").is_some() {
            match &r {
                Ok(rep) => eprintln!("[{tag}<] {} ({} lines)", rep.status, rep.lines.len()),
                Err(e) => eprintln!("[{tag}!!] {e}"),
            }
        }
        r
    }

    /// send pre-built literal command bytes (APPEND), then collect tagged reply
    #[allow(dead_code)] // client surface retained for future phases
    pub fn command_raw(&mut self, bytes: &[u8]) -> std::io::Result<Reply> {
        if std::env::var_os("ISMAIL_DEBUG").is_some() {
            let head: String = bytes.iter().take(60).map(|b| *b as char).collect();
            eprintln!("[raw>] {head}...");
        }
        self.stream.write_all(bytes)?;
        self.stream.flush()?;
        let tag = format!("a{}", self.tag);
        let r = self.collect(tag.clone());
        if std::env::var_os("ISMAIL_DEBUG").is_some() {
            match &r {
                Ok(rep) => eprintln!("[{tag}<] {} ({} lines)", rep.status, rep.lines.len()),
                Err(e) => eprintln!("[{tag}!!] {e}"),
            }
        }
        r
    }

    fn collect(&mut self, tag: String) -> std::io::Result<Reply> {
        let mut lines = Vec::new();
        let mut literal: Option<Vec<u8>> = None;
        loop {
            let line = self.read_line()?;
            if line.is_empty() {
                continue;
            }
            if line.starts_with(&tag) {
                let status = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("BAD")
                    .to_uppercase();
                return Ok(Reply {
                    status,
                    status_text: line,
                    lines,
                    literal,
                });
            }
            lines.push(line.clone());
            // literal announcement at end of line: {NNN} or {NNN+}
            if let Some(n) = trailing_literal_len(&line) {
                literal = Some(self.read_exact_n(n)?);
            }
        }
    }

    pub fn capability(&mut self) -> std::io::Result<()> {
        let r = self.command("CAPABILITY")?;
        self.caps = r
            .lines
            .iter()
            .filter(|l| l.starts_with("* CAPABILITY"))
            .flat_map(|l| l.split_whitespace().skip(2).map(str::to_string))
            .collect();
        Ok(())
    }

    /// RFC 2971 client identification. GMX/1&1 answer "NO Unsafe Login" to
    /// LOGIN for clients that never send ID; servers without the capability
    /// reply BAD, which must be ignored. Only sent as a retry (see try_connect
    /// in sync.rs): upstream imapsync 2.326 never sends ID at all, and GMX
    /// answers a bogus "authentication failed" to sessions whose ID name it
    /// does not know (observed 2026-12-04: name "iSMAIL" blocked on
    /// pooh85@gmx.de while "imapsync" and no-ID both log in). We identify as
    /// imapsync - we ARE an imapsync-compatible client (same CLI contract).
    pub fn send_id(&mut self) {
        let _ = self.command(r#"ID ("name" "imapsync" "version" "2.326")"#);
    }

    pub fn login(&mut self, user: &str, pass: &str) -> std::io::Result<()> {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let r = self.command(&format!("LOGIN \"{}\" \"{}\"", esc(user), esc(pass)))?;
        if r.status != "OK" {
            // PermissionDenied marks a server-side authentication rejection:
            // sync::connect maps it to imapsync's EXIT_AUTHENTICATION_FAILURE_USERn
            // and must NOT retry it (imapsync logs in once and gives up).
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("LOGIN failed: {} {}", r.status, r.status_text),
            ));
        }
        Ok(())
    }

    pub fn authenticate_xoauth2(&mut self, user: &str, token: &str) -> std::io::Result<()> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        let resp = format!("user={user}\x01auth=Bearer {token}\x01\x01");
        let b64 = base64::engine::general_purpose::STANDARD.encode(resp);
        self.stream
            .write_all(format!("{tag} AUTHENTICATE XOAUTH2 {b64}\r\n").as_bytes())?;
        self.stream.flush()?;
        let r = self.collect(tag)?;
        if r.status != "OK" {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "AUTHENTICATE XOAUTH2 failed",
            ));
        }
        Ok(())
    }

    pub fn select(&mut self, mbox: &str) -> std::io::Result<u64> {
        let q = quoted(mbox);
        let r = self.command(&format!("SELECT {q}"))?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "SELECT {mbox}: {}",
                r.status
            )));
        }
        Ok(r.lines
            .iter()
            .find_map(|l| l.strip_prefix("* ").and_then(|s| s.strip_suffix(" EXISTS")))
            .and_then(|n| n.parse().ok())
            .unwrap_or(0))
    }

    pub fn create(&mut self, mbox: &str) -> std::io::Result<()> {
        let _ = self.command(&format!("CREATE {}", quoted(mbox)))?;
        Ok(())
    }

    /// (flags, name) for every selectable folder (\Noselect containers dropped).
    pub fn list(&mut self) -> std::io::Result<Vec<(Vec<String>, String)>> {
        let r = self.command(r#"LIST "" *"#)?;
        // hard error on NO/BAD (same class as the SEARCH fix below): a failed
        // LIST must never look like "this account has no folders".
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "LIST failed: {}",
                r.status_text
            )));
        }
        let mut out = Vec::new();
        for l in r.lines {
            if let Some(rest) = l.strip_prefix("* LIST ") {
                if let Some((flags, name)) = parse_list(rest) {
                    // imapsync never syncs into \Noselect containers (e.g. Gmail's
                    // "[Google Mail]" root, which answers SELECT with NO).
                    if flags.iter().any(|f| f.eq_ignore_ascii_case("\\noselect")) {
                        continue;
                    }
                    out.push((flags, name));
                }
            }
        }
        Ok(out)
    }

    #[allow(dead_code)] // client surface retained for future phases
    pub fn list_all(&mut self) -> std::io::Result<Vec<String>> {
        Ok(self.list()?.into_iter().map(|(_, n)| n).collect())
    }

    pub fn uid_search_all(&mut self) -> std::io::Result<Vec<u64>> {
        let r = self.command("UID SEARCH 1:*")?;
        // imapsync bug #561: a NO/BAD SEARCH (rate-limit, transient server error)
        // must NEVER be treated as an empty mailbox - silent message skipping.
        // Hard error -> exit 1, retry later.
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "UID SEARCH failed: {}",
                r.status_text
            )));
        }
        let mut out = Vec::new();
        if let Some(line) = r.lines.iter().find(|l| l.starts_with("* SEARCH")) {
            out = line
                .split_whitespace()
                .skip(2)
                .filter_map(|n| n.parse().ok())
                .collect();
        }
        Ok(out)
    }

    pub fn uid_fetch_meta(&mut self, uid: u64) -> std::io::Result<FetchItem> {
        let r = self.command(&format!(
            "UID FETCH {uid} (UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"
        ))?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "UID FETCH {uid}: {}",
                r.status
            )));
        }
        let joined = r.lines.join(" ");
        let mut f = parse_fetch(&joined).unwrap_or(FetchItem {
            uid,
            flags: vec![],
            internaldate: String::new(),
            size: 0,
            body: None,
            header: None,
        });
        f.header = r.literal;
        Ok(f)
    }

    pub fn uid_fetch_body(&mut self, uid: u64) -> std::io::Result<Vec<u8>> {
        let r = self.command(&format!("UID FETCH {uid} (BODY.PEEK[])"))?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "UID FETCH {uid} body: {}",
                r.status
            )));
        }
        r.literal
            .ok_or_else(|| std::io::Error::other("no body literal"))
    }

    /// APPEND with INTERNALDATE + flags; returns (dest_uid, validity) if APPENDUID supported.
    pub fn append(
        &mut self,
        mbox: &str,
        msg: &[u8],
        flags: &[String],
        internaldate: &str,
    ) -> std::io::Result<Option<u64>> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        let fl = if flags.is_empty() {
            String::new()
        } else {
            format!(" ({})", flags.join(" "))
        };
        let dt = if internaldate.is_empty() {
            String::new()
        } else {
            format!(" \"{internaldate}\"")
        };
        let cmd = format!(
            "{tag} APPEND {}{fl}{dt} {{{}}}\r\n",
            quoted(mbox),
            msg.len()
        );
        self.stream.write_all(cmd.as_bytes())?;
        self.stream.flush()?;
        // Wait for the continuation request before sending the literal. Stalwart
        // (verified 2026-12-01) prints "+ Ready for N bytes" but then never
        // consumes a pipelined literal - the tagged reply never arrives (EAGAIN).
        loop {
            let line = self.read_line()?;
            if line.starts_with('+') {
                break;
            }
            if line.starts_with(&tag) {
                return Err(std::io::Error::other(format!(
                    "APPEND rejected early: {line}"
                )));
            }
        }
        self.stream.write_all(msg)?;
        self.stream.write_all(b"\r\n")?;
        self.stream.flush()?;
        let r = self.collect(tag.clone())?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "APPEND {}: {}",
                mbox, r.status
            )));
        }
        // tagged line: "a1 OK [APPENDUID <validity> <uid>] appended"
        Ok(r.status_text
            .split("APPENDUID ")
            .nth(1)
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|n| n.parse().ok()))
    }

    pub fn uid_store(&mut self, uid: u64, op: &str, flags: &[String]) -> std::io::Result<()> {
        let r = self.command(&format!("UID STORE {uid} {op} ({})", flags.join(" ")))?;
        // the --delete1 path runs through STORE+EXPUNGE: a refused flag write must
        // not let a transcript claim a source message was deleted when it was not.
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "UID STORE {uid}: {}",
                r.status_text
            )));
        }
        Ok(())
    }

    pub fn expunge(&mut self) -> std::io::Result<()> {
        let r = self.command("EXPUNGE")?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!("EXPUNGE: {}", r.status_text)));
        }
        Ok(())
    }

    /// RFC 2177 IDLE: wait up to `wait` for an untagged push while the mailbox is
    /// selected. Re-issuing on Renew is the standard defense against the ~29 minute
    /// server-side IDLE timeout (Gmail). Caller must DONE-handle every return path.
    pub fn idle(&mut self, wait: Duration) -> std::io::Result<IdleEvent> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        if std::env::var_os("ISMAIL_DEBUG").is_some() {
            eprintln!("[{tag}>] IDLE (wait {}s)", wait.as_secs());
        }
        self.stream
            .write_all(format!("{tag} IDLE\r\n").as_bytes())?;
        self.stream.flush()?;
        let cont = self.read_line()?;
        if !cont.starts_with('+') {
            return Ok(IdleEvent::Dropped); // no continuation (NO/BAD/early close)
        }
        self.sock.set_read_timeout(Some(wait))?;
        let ev = loop {
            match self.read_line() {
                Ok(line) if line.is_empty() => break IdleEvent::Dropped, // EOF
                Ok(line) if line.starts_with('*') && line.to_uppercase().contains("EXISTS") => {
                    break IdleEvent::Exists;
                }
                Ok(line) if line.to_uppercase().contains("BYE") => break IdleEvent::Dropped,
                Ok(line) if line.starts_with(&tag) => break IdleEvent::Dropped,
                Ok(_) => continue, // other untagged (RECENT/EXPUNGE/FETCH): keep waiting
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    break IdleEvent::Renew;
                }
                Err(e) => {
                    self.sock
                        .set_read_timeout(Some(Duration::from_secs(60)))
                        .ok();
                    return Err(e);
                }
            }
        };
        // DONE + drain the tagged completion (best effort - some servers just close)
        self.sock
            .set_read_timeout(Some(Duration::from_secs(10)))
            .ok();
        let _ = self.stream.write_all(b"DONE\r\n");
        let _ = self.stream.flush();
        for _ in 0..8 {
            match self.read_line() {
                Ok(l) if l.starts_with(&tag) => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        self.sock
            .set_read_timeout(Some(Duration::from_secs(60)))
            .ok();
        Ok(ev)
    }

    pub fn logout(&mut self) -> std::io::Result<()> {
        let _ = self.command("LOGOUT");
        Ok(())
    }
}

/// Mask credential-bearing arguments in the ISMAIL_DEBUG command trace.
fn redact_secrets(cmd: &str) -> String {
    if cmd.starts_with("LOGIN") || cmd.starts_with("AUTHENTICATE") {
        format!("{} ***", cmd.split_whitespace().next().unwrap_or(""))
    } else {
        cmd.to_string()
    }
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn trailing_literal_len(line: &str) -> Option<usize> {
    let end = line.strip_suffix('}')?;
    let start = end.rfind('{')?;
    let inner = end[start + 1..].trim_end_matches('+');
    inner.parse().ok()
}

/// Parse one LIST response tail: `(\HasChildren \Noselect) "/" "[Google Mail]"`.
/// Flags may contain spaces, so whitespace-split is wrong - scan instead:
/// flags `(...)`, delimiter (quoted | NIL | literal), name (quoted | literal{N}).
/// Returns (flags, name).
fn parse_list(rest: &str) -> Option<(Vec<String>, String)> {
    let b: Vec<char> = rest.chars().collect();
    let mut i = 0;
    fn skip_ws(b: &[char], i: &mut usize) {
        while *i < b.len() && b[*i].is_whitespace() {
            *i += 1;
        }
    }
    // flags
    skip_ws(&b, &mut i);
    let mut flags = Vec::new();
    if i < b.len() && b[i] == '(' {
        let start = i + 1;
        while i < b.len() && b[i] != ')' {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        flags = b[start..i]
            .iter()
            .collect::<String>()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        i += 1;
    }
    // read one token: quoted (with \ escapes), NIL word, or literal {N}
    fn token(b: &[char], i: &mut usize) -> Option<String> {
        skip_ws(b, i);
        if *i >= b.len() {
            return None;
        }
        match b[*i] {
            '"' => {
                *i += 1;
                let mut s = String::new();
                while *i < b.len() && b[*i] != '"' {
                    if b[*i] == '\\' && *i + 1 < b.len() {
                        *i += 1;
                    }
                    s.push(b[*i]);
                    *i += 1;
                }
                *i += 1; // closing quote
                Some(s)
            }
            '{' => {
                let st = *i;
                while *i < b.len() && b[*i] != '}' {
                    *i += 1;
                }
                let n: usize = b[st + 1..*i]
                    .iter()
                    .collect::<String>()
                    .trim_end_matches('+')
                    .parse()
                    .ok()?;
                *i += 1;
                if b.get(*i).copied() == Some('\r') {
                    *i += 1;
                }
                if b.get(*i).copied() == Some('\n') {
                    *i += 1;
                }
                let end = (*i + n).min(b.len());
                let s: String = b[*i..end].iter().collect();
                *i = end;
                Some(s)
            }
            _ => {
                let st = *i;
                while *i < b.len() && !b[*i].is_whitespace() {
                    *i += 1;
                }
                Some(b[st..*i].iter().collect())
            }
        }
    }
    let _delim = token(&b, &mut i)?; // delimiter (or NIL) - not needed for name
    let name = token(&b, &mut i)?;
    if name.is_empty() {
        return None;
    }
    Some((flags, name))
}

fn parse_fetch(s: &str) -> Option<FetchItem> {
    let uid = extract_after(s, "UID ")?;
    let size = extract_after(s, "RFC822.SIZE ").unwrap_or(0);
    let internaldate = s
        .find("INTERNALDATE \"")
        .map(|i| s[i + 14..].split('"').next().unwrap_or("").to_string())
        .unwrap_or_default();
    let flags: Vec<String> = s
        .find("FLAGS (")
        .map(|i| {
            s[i + 7..]
                .split(')')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(FetchItem {
        uid,
        flags,
        internaldate,
        size,
        body: None,
        header: None,
    })
}

fn extract_after(s: &str, pat: &str) -> Option<u64> {
    s.find(pat)
        .map(|i| {
            s[i + pat.len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
        })
        .and_then(|n| n.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_literal() {
        assert_eq!(trailing_literal_len("a1 OK {42}"), Some(42));
        assert_eq!(trailing_literal_len("* 1 FETCH {1000+}"), Some(1000));
        assert_eq!(trailing_literal_len("* FLAGS (\\Seen)"), None);
    }

    #[test]
    fn list_name_parsing() {
        assert_eq!(
            parse_list(r#"(\HasNoChildren) "/" "INBOX""#).map(|(_, n)| n),
            Some("INBOX".to_string())
        );
        assert_eq!(
            parse_list(r#"() "." "Archiv/2024""#).map(|(_, n)| n),
            Some("Archiv/2024".to_string())
        );
        // Gmail: flags group contains a SPACE (the production bug this parser had),
        // and the \Noselect container must be identifiable from the flags.
        let (flags, name) = parse_list(r#"(\HasChildren \Noselect) "/" "[Google Mail]""#).unwrap();
        assert_eq!(name, "[Google Mail]");
        assert!(flags.iter().any(|f| f.eq_ignore_ascii_case("\\noselect")));
        // unquoted literal name + NIL delimiter
        assert_eq!(
            parse_list(r#"(\HasNoChildren) NIL INBOX"#).map(|(_, n)| n),
            Some("INBOX".to_string())
        );
        // escaped quote inside a name
        assert_eq!(
            parse_list(r#"() "." "we\"ird""#).map(|(_, n)| n),
            Some("we\"ird".to_string())
        );
        // modified-UTF7 name as Gmail sends it
        assert_eq!(
            parse_list(r#"(\Drafts \HasNoChildren) "/" "[Google Mail]/Entw&APw-rfe""#)
                .map(|(_, n)| n),
            Some("[Google Mail]/Entw&APw-rfe".to_string())
        );
    }

    #[test]
    fn fetch_meta_parsing() {
        let f = parse_fetch(
            "* 3 FETCH (UID 1042 FLAGS (\\Seen $Important) INTERNALDATE \"01-Dec-2026 10:00:00 +0100\" RFC822.SIZE 5511)",
        )
        .unwrap();
        assert_eq!(f.uid, 1042);
        assert_eq!(f.size, 5511);
        assert!(f.flags.contains(&"\\Seen".to_string()));
        assert_eq!(f.internaldate, "01-Dec-2026 10:00:00 +0100");
    }
}

#[cfg(test)]
mod pq_tests {
    /// The TLS provider must stay aws-lc-rs: the hybrid post-quantum key
    /// exchange X25519MLKEM768 (ML-KEM-768 + X25519, NIST FIPS 203) exists
    /// only there (rustls manual). ring stays in the tree for the OIDC RSA
    /// id_token verification only. Servers that do not speak the hybrid group
    /// fall back to classical X25519 automatically.
    #[test]
    fn default_provider_offers_post_quantum_kex() {
        // same pin main() installs, so the test asserts the shipped default
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let p = rustls::crypto::CryptoProvider::get_default().expect("default installed");
        assert!(
            p.kx_groups
                .iter()
                .any(|g| format!("{:?}", g.name()).contains("MLKEM")),
            "hybrid ML-KEM group must be offered"
        );
    }
}
