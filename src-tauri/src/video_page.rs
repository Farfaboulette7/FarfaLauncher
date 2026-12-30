//! Petite page locale qui lit une vidéo YouTube. YouTube refuse (erreur 153) un lecteur placé dans
//! une page sans adresse web, ce qu'est l'interface du launcher sous Mac : le cadre passe
//! donc par `http://127.0.0.1`, sous Windows aussi (Linux : navigateur). Elle ne sert que cette page, seulement à ce PC.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::{log_err, AppError, AppResult};

/// Identifiant YouTube : il vient du serveur, il ne doit rien pouvoir ajouter à une adresse.
pub fn valid(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// Adresse de la page pour cette vidéo. La page est servie jusqu'à la fermeture du launcher.
pub fn url(id: &str) -> AppResult<String> {
    static PORT: OnceLock<u16> = OnceLock::new();
    if !valid(id) {
        return Err(AppError::Internal);
    }
    let failed = |e: std::io::Error| log_err(AppError::Internal, "page des vidéos", e);
    let port = match PORT.get() {
        Some(port) => *port,
        None => {
            let server = TcpListener::bind("127.0.0.1:0").map_err(failed)?;
            let port = server.local_addr().map_err(failed)?.port();
            std::thread::spawn(move || {
                for stream in server.incoming().flatten() {
                    std::thread::spawn(move || drop(answer(stream)));
                }
            });
            *PORT.get_or_init(|| port)
        }
    };
    Ok(format!("http://127.0.0.1:{port}/{id}"))
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new(stream.try_clone()?.take(8192)).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    // Le reste de la demande est lu : fermer avant ferait échouer la réponse sous Windows.
    while lines.next().transpose()?.is_some_and(|l| !l.is_empty()) {}
    let id = first.strip_prefix("GET /").and_then(|r| r.split(' ').next()).filter(|id| valid(id));
    let (status, page) = match id {
        Some(id) => (
            "200 OK",
            format!(
                r#"<!DOCTYPE html><html lang="fr"><meta charset="utf-8"><title>Vidéo</title><style>html,body,iframe{{margin:0;width:100%;height:100%;border:0;background:#000;display:block;overflow:hidden}}</style><iframe src="https://www.youtube-nocookie.com/embed/{id}?autoplay=1&rel=0" title="Vidéo" allow="autoplay; encrypted-media; fullscreen; picture-in-picture" allowfullscreen referrerpolicy="strict-origin-when-cross-origin"></iframe></html>"#
            ),
        ),
        None => ("404 Not Found", String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-src https://www.youtube-nocookie.com\r\nReferrer-Policy: strict-origin-when-cross-origin\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
        page.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_only_for_a_video() {
        let url = url("c7tlAD5w_zg").unwrap();
        let (host, _) = url.trim_start_matches("http://").split_once('/').unwrap();
        let get = |path: &str| {
            let mut s = TcpStream::connect(host).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut text = String::new();
            s.read_to_string(&mut text).unwrap();
            text
        };
        assert!(get("/c7tlAD5w_zg").contains("embed/c7tlAD5w_zg?"));
        assert!(get("/favicon.ico").starts_with("HTTP/1.1 404"));
        for bad in ["", "court", "c7tlAD5w_z\"", "../../../..", "c7tlAD5w_zgx"] {
            assert!(super::url(bad).is_err(), "{bad}");
        }
    }
}
