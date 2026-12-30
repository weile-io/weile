//! Gespeicherte Links: die Seite zu einer Adresse holen und Adressen im Browser öffnen.
//!
//! Geholt wird nur auf Wunsch der Oberfläche, wenn jemand eine Adresse einfügt oder „Neu abrufen“ wählt: nie beim
//! Anzeigen, durch den Sync oder durch einen Agenten. Titel und Beschreibung liest die Oberfläche aus dem Ergebnis
//! (`src/lib/webLinks.ts`), mit einem Parser, der nichts ausführt und nichts nachlädt.
//!
//! Adressen im eigenen Netz (Router, NAS, dieser Rechner) holt Weile nicht, auch nicht über eine Weiterleitung oder einen
//! Namen, der dorthin zeigt: Eine fremde Seite könnte Weile sonst dorthin schicken. Hinter einem Proxy löst dieser die
//! Namen auf; dann sind nur die Adressen selbst geprüft.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{header, redirect, Client, Url};
use weile_core::tr;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Mehr wird nicht gelesen; die Angaben stehen am Anfang der Seite.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

/// Der Anfang einer Seite, bis zum Ende ihres Kopfs.
#[derive(Debug, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FetchedPage {
    /// Adresse nach allen Weiterleitungen.
    pub url: String,
    pub html: String,
}

/// Welche Adressen erlaubt sind; Tests lassen den eigenen Rechner zu.
type Allowed = fn(IpAddr) -> bool;

/// Liegt die Adresse im öffentlichen Netz?
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => {
            let s = ip.segments();
            // Öffentlich ist nur 2000::/3. Darin 6to4 (2002::/16), Teredo (2001::/32) und Beispiele (2001:db8::/32):
            // Die ersten beiden enthalten eine IPv4-Adresse.
            match ip.to_ipv4_mapped() {
                Some(v4) => is_public_v4(v4),
                None => {
                    s[0] & 0xe000 == 0x2000
                        && s[0] != 0x2002
                        && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 0xdb8))
                }
            }
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224 // Multicast, reserviert, Broadcast
        || (a == 100 && (64..128).contains(&b)) // Adressen hinter dem Anbieter
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19)))
}

fn own_network() -> String {
    tr!(
        "Adressen im eigenen Netz ruft Weile nicht ab",
        "Weile does not fetch addresses in your own network"
    )
}

/// Nur `http` und `https`, ohne Zugangsdaten.
fn web_url(url: &str) -> Result<Url, String> {
    let bad = || {
        tr!(
            "Bitte eine Adresse mit https:// oder http:// angeben",
            "Please enter an address starting with https:// or http://"
        )
    };
    let url = Url::parse(url.trim()).map_err(|_| bad())?;
    let web = matches!(url.scheme(), "http" | "https") && url.has_host();
    if web && url.username().is_empty() && url.password().is_none() {
        Ok(url)
    } else {
        Err(bad())
    }
}

/// Steht im Namen selbst schon eine Adresse, geht sie nicht durch [`PublicOnly`].
fn host_allowed(url: &Url, allowed: Allowed) -> bool {
    let host = url.host_str().unwrap_or_default();
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    literal.parse::<IpAddr>().map_or(true, allowed)
}

/// Löst Namen auf und lässt nur erlaubte Adressen übrig. Die Verbindung nimmt genau diese, eine zweite Auflösung mit
/// anderem Ergebnis gibt es nicht.
struct PublicOnly(Allowed);

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let allowed = self.0;
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let found: Vec<SocketAddr> = found.filter(|a| allowed(a.ip())).collect();
            if found.is_empty() {
                return Err(own_network().into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

fn client(allowed: Allowed) -> Result<Client, String> {
    Client::builder()
        .timeout(TIMEOUT)
        .user_agent(concat!("Weile/", env!("CARGO_PKG_VERSION")))
        .referer(false)
        .dns_resolver(Arc::new(PublicOnly(allowed)))
        .redirect(redirect::Policy::custom(move |next| {
            if next.previous().len() > MAX_REDIRECTS {
                next.error(tr!("zu viele Weiterleitungen", "too many redirects"))
            } else if web_url(next.url().as_str()).is_err() || !host_allowed(next.url(), allowed) {
                next.error(own_network())
            } else {
                next.follow()
            }
        }))
        .build()
        .map_err(|e| e.to_string())
}

async fn fetch(url: &str, allowed: Allowed) -> Result<FetchedPage, String> {
    let url = web_url(url)?;
    if !host_allowed(&url, allowed) {
        return Err(own_network());
    }
    let failed = |e: reqwest::Error| {
        tr!(
            "Abruf fehlgeschlagen: {}",
            "Fetch failed: {}",
            crate::calendar::describe(&e)
        )
    };
    let language = tr!("de,en;q=0.7", "en,de;q=0.7");
    let request = client(allowed)?
        .get(url)
        .header(header::ACCEPT, "text/html, application/xhtml+xml")
        .header(header::ACCEPT_LANGUAGE, language);
    let mut resp = request.send().await.map_err(failed)?;
    if !resp.status().is_success() {
        return Err(tr!(
            "Die Seite antwortet mit {}",
            "The page answered {}",
            resp.status()
        ));
    }
    let kind = resp.headers().get(header::CONTENT_TYPE);
    let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or("text/html");
    let kind = kind.to_ascii_lowercase();
    if !kind.starts_with("text/html") && !kind.starts_with("application/xhtml") {
        return Err(tr!(
            "Unter der Adresse liegt keine Webseite",
            "The address does not lead to a web page"
        ));
    }
    let url = resp.url().to_string();
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(failed)? {
        let from = body.len().saturating_sub(HEAD_END.len());
        let room = MAX_BYTES - body.len();
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if let Some(at) = find(&body[from..], HEAD_END) {
            body.truncate(from + at);
            break;
        }
        if body.len() >= MAX_BYTES {
            break;
        }
    }
    let html = decode(&body, charset(&kind));
    Ok(FetchedPage { url, html })
}

const HEAD_END: &[u8] = b"</head";

/// Stelle von `what` (klein geschrieben) in `text`, ohne Unterschied zwischen Groß und Klein.
fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len())
        .position(|w| w.eq_ignore_ascii_case(what))
}

/// Der Name hinter `charset=`, im Kopf der Antwort oder in der Seite.
fn charset(text: &str) -> Option<&'static encoding_rs::Encoding> {
    let at = find(text.as_bytes(), b"charset=")? + "charset=".len();
    let rest = text.get(at..)?.trim_start_matches(['"', '\'', ' ']);
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && !"-_:".contains(c));
    encoding_rs::Encoding::for_label(&rest.as_bytes()[..end.unwrap_or(rest.len())])
}

/// `named`: die Kodierung laut Antwort. Sonst gilt, was die Seite selbst nennt, sonst UTF-8, sonst Windows-1252.
fn decode(body: &[u8], named: Option<&'static encoding_rs::Encoding>) -> String {
    let start = String::from_utf8_lossy(&body[..body.len().min(4096)]);
    if let Some(encoding) = named.or_else(|| charset(&start)) {
        return encoding.decode(body).0.into_owned();
    }
    let (text, _, broken) = encoding_rs::UTF_8.decode(body);
    if broken && std::str::from_utf8(body).is_err_and(|e| e.error_len().is_some()) {
        return encoding_rs::WINDOWS_1252.decode(body).0.into_owned();
    }
    text.into_owned()
}

/// Holt den Anfang der Seite unter `url`.
#[tauri::command]
pub async fn fetch_page(url: String) -> Result<FetchedPage, String> {
    fetch(&url, is_public).await
}

/// Öffnet eine Adresse aus einer Notiz im Standardbrowser. Anders als `open_project_link` nimmt es jede Adresse, aber nur
/// `http` und `https`: Andere Schemas (`file:`, eigene Programme) öffnete das System sonst ebenso.
#[cfg(desktop)]
#[tauri::command]
pub fn open_link(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let url = web_url(&url)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Antwortet auf jede Verbindung mit dem, was `answer` zu Anfrage und Portnummer liefert.
    async fn serve(answer: fn(&str, u16) -> Vec<u8>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let _ = s.write_all(&answer(&request, port)).await;
            }
        });
        port
    }

    fn ok(kind: &str, body: &[u8]) -> Vec<u8> {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        [head.as_bytes(), body].concat()
    }

    const ANY: Allowed = |_| true;

    #[test]
    fn only_public_addresses_count() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.178.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.0.1",
            "2002:c0a8:1::1",
            "64:ff9b::a00:1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "100.128.0.1", "2a00:1450:4001:82a::200e"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn only_web_addresses_are_opened_or_fetched() {
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:a@example.org",
            "https://user:geheim@example.org",
            "beispiel",
            "",
        ] {
            assert!(web_url(url).is_err(), "{url}");
        }
        assert!(web_url(" https://example.org/a?b=c#d ").is_ok());
        // `Url` schreibt Adressen in jeder Schreibweise gleich.
        for url in [
            "http://2130706433/",
            "http://0x7f.1/",
            "http://[::1]:80/",
            "http://192.168.0.1",
        ] {
            assert!(!host_allowed(&web_url(url).unwrap(), is_public), "{url}");
        }
    }

    #[tokio::test]
    async fn reads_the_head_and_follows_redirects() {
        let port = serve(|request, port| {
            if request.starts_with("GET /kurz ") {
                return format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/lang\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into();
            }
            assert!(!request.to_ascii_lowercase().contains("referer"));
            ok("text/html", b"<head><meta charset='iso-8859-1'><title>Caf\xe9</title></HEAD><body>nicht dabei")
        })
        .await;
        let page = fetch(&format!("http://127.0.0.1:{port}/kurz"), ANY)
            .await
            .unwrap();
        assert_eq!(page.url, format!("http://127.0.0.1:{port}/lang"));
        assert_eq!(
            page.html,
            "<head><meta charset='iso-8859-1'><title>Café</title>"
        );
    }

    #[tokio::test]
    async fn refuses_the_own_network_by_address_name_and_redirect() {
        let port = serve(|_, _| ok("text/html", b"<title>Router</title>")).await;
        for host in ["127.0.0.1", "localhost"] {
            assert!(fetch(&format!("http://{host}:{port}/"), is_public)
                .await
                .is_err());
        }
        // Der Name ist erlaubt, das Ziel der Weiterleitung nicht.
        let port = serve(|_, port| {
            format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.2:{port}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into()
        })
        .await;
        let first_only: Allowed = |ip| ip == IpAddr::from([127, 0, 0, 1]);
        let err = fetch(&format!("http://127.0.0.1:{port}/"), first_only)
            .await
            .unwrap_err();
        assert!(err.contains(&own_network()), "{err}");
    }

    #[tokio::test]
    async fn gives_up_on_loops_errors_files_and_reads_only_so_much() {
        let port = serve(|request, port| {
            if request.starts_with("GET /kreis ") {
                format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/kreis\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into()
            } else if request.starts_with("GET /weg ") {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            } else if request.starts_with("GET /pdf ") {
                ok("application/pdf", b"%PDF")
            } else {
                ok("text/html", &vec![b'x'; MAX_BYTES + 5000])
            }
        })
        .await;
        let at = |path: &str| format!("http://127.0.0.1:{port}/{path}");
        for path in ["kreis", "weg", "pdf"] {
            assert!(fetch(&at(path), ANY).await.is_err(), "{path}");
        }
        assert_eq!(
            fetch(&at("gross"), ANY).await.unwrap().html.len(),
            MAX_BYTES
        );
    }

    #[test]
    fn decodes_what_the_page_says() {
        let utf8 = "Größe".as_bytes();
        assert_eq!(decode(utf8, None), "Größe");
        assert_eq!(decode(b"Gr\xf6\xdfe", None), "Größe");
        // Mitten im Zeichen abgeschnitten ist kein anderer Zeichensatz.
        assert!(decode(&utf8[..3], None).starts_with("Gr"));
        assert_eq!(
            decode(utf8, charset("text/html; charset=\"UTF-8\"")),
            "Größe"
        );
        assert!(charset("text/html").is_none());
    }
}
