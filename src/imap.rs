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
    pub status: String, // OK | NO | BAD
    pub status_text: String, // full tagged line (APPENDUID etc.)
    pub lines: Vec<String>,
    pub literal: Option<Vec<u8>>, // single literal payload (FETCH/APPEND flows)
}

pub struct Imap {
    stream: Boxed,
    base: Option<TcpStream>, // kept for STARTTLS upgrade
    tag: u32,
    pub caps: Vec<String>,
}

pub struct FetchItem {
    pub uid: u64,
    pub flags: Vec<String>,
    pub internaldate: String,
    pub size: u64,
    pub body: Option<Vec<u8>>,
    pub header: Option<Vec<u8>>,
}

impl Imap {
    pub fn connect(host: &str, port: u16, implicit_tls: bool) -> std::io::Result<(Imap, String)> {
        let tcp = TcpStream::connect((host, port))?;
        tcp.set_read_timeout(Some(Duration::from_secs(60)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(60)))?;
        let mut im = Imap { stream: Box::new(tcp.try_clone()?), base: Some(tcp), tag: 0, caps: vec![] };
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
        let tcp = self.base.take().ok_or_else(|| {
            std::io::Error::other("connection already upgraded")
        })?;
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
        self.stream.write_all(format!("{tag} {cmd}\r\n").as_bytes())?;
        self.stream.flush()?;
        self.collect(tag)
    }

    /// send pre-built literal command bytes (APPEND), then collect tagged reply
    pub fn command_raw(&mut self, bytes: &[u8]) -> std::io::Result<Reply> {
        self.stream.write_all(bytes)?;
        self.stream.flush()?;
        let tag = format!("a{}", self.tag);
        self.collect(tag)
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
                let status = line.split_whitespace().nth(1).unwrap_or("BAD").to_uppercase();
                return Ok(Reply { status, status_text: line, lines, literal });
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

    pub fn login(&mut self, user: &str, pass: &str) -> std::io::Result<()> {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let r = self.command(&format!("LOGIN \"{}\" \"{}\"", esc(user), esc(pass)))?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!(
                "LOGIN failed: {}",
                r.lines.last().cloned().unwrap_or_default()
            )));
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
            return Err(std::io::Error::other("AUTHENTICATE XOAUTH2 failed"));
        }
        Ok(())
    }

    pub fn select(&mut self, mbox: &str) -> std::io::Result<u64> {
        let q = quoted(mbox);
        let r = self.command(&format!("SELECT {q}"))?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!("SELECT {mbox}: {}", r.status)));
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

    pub fn list_all(&mut self) -> std::io::Result<Vec<String>> {
        let r = self.command(r#"LIST "" *"#)?;
        let mut out = Vec::new();
        for l in r.lines {
            if let Some(rest) = l.strip_prefix("* LIST ") {
                if let Some(name) = parse_list_name(rest) {
                    out.push(name);
                }
            }
        }
        Ok(out)
    }

    pub fn uid_search_all(&mut self) -> std::io::Result<Vec<u64>> {
        let r = self.command("UID SEARCH 1:*")?;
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
            return Err(std::io::Error::other(format!("UID FETCH {uid}: {}", r.status)));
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
        r.literal.ok_or_else(|| std::io::Error::other("no body literal"))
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
        let mut cmd = format!("{tag} APPEND {}{fl}{dt} {{{}}}\r\n", quoted(mbox), msg.len());
        cmd.push_str(std::str::from_utf8(msg).map_err(std::io::Error::other)?);
        cmd.push_str("\r\n");
        let r = self.command_raw(cmd.as_bytes())?;
        if r.status != "OK" {
            return Err(std::io::Error::other(format!("APPEND {}: {}", mbox, r.status)));
        }
        // tagged line: "a1 OK [APPENDUID <validity> <uid>] appended"
        Ok(r.status_text
            .split("APPENDUID ")
            .nth(1)
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|n| n.parse().ok()))
    }

    pub fn uid_store(&mut self, uid: u64, op: &str, flags: &[String]) -> std::io::Result<()> {
        let _ = self.command(&format!(
            "UID STORE {uid} {op} ({})",
            flags.join(" ")
        ))?;
        Ok(())
    }

    pub fn expunge(&mut self) -> std::io::Result<()> {
        let _ = self.command("EXPUNGE")?;
        Ok(())
    }

    pub fn logout(&mut self) -> std::io::Result<()> {
        let _ = self.command("LOGOUT");
        Ok(())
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

fn parse_list_name(rest: &str) -> Option<String> {
    // (\HasNoChildren) "/" "Folder Name"  |  unquoted name
    let mut it = rest.splitn(3, " ");
    it.next()?; // flags
    it.next()?; // delimiter
    let name = it.next()?.trim();
    let name = name.trim_start();
    if let Some(n) = name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) {
        Some(n.to_string())
    } else if name.starts_with('(') {
        None
    } else {
        Some(name.to_string())
    }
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
        .map(|i| s[i + 7..].split(')').next().unwrap_or("").split_whitespace().map(str::to_string).collect())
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
            parse_list_name(r#"(\HasNoChildren) "/" "INBOX""#).as_deref(),
            Some("INBOX")
        );
        assert_eq!(
            parse_list_name(r#"() "." "Archiv/2024""#).as_deref(),
            Some("Archiv/2024")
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
