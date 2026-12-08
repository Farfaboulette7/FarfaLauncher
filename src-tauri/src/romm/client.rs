//! Client HTTP RomM (voir docs/romm-api.md).

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use reqwest::{RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::Serialize;
use url::Url;

use crate::error::{log_err, AppError, AppResult};

const USER_AGENT: &str = concat!("FarfaLauncher/", env!("CARGO_PKG_VERSION"));
const API_TIMEOUT: Duration = Duration::from_secs(45);
/// Téléchargements (`get_stream`, sans délai global) : temps maximum sans rien recevoir, ni
/// en-têtes ni données. Un serveur muet ne bloque donc jamais un lancement (L6).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Normalise l'adresse saisie par l'utilisateur.
/// - ajoute `https://` si aucun schéma n'est donné ;
/// - refuse `http://` sauf sur le réseau local (localhost, IP privées, `.local`) ;
/// - retire la requête, le fragment et le `/` final.
pub fn normalize_server_url(input: &str) -> AppResult<String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(AppError::InvalidServerUrl);
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let mut url = Url::parse(&with_scheme).map_err(|_| AppError::InvalidServerUrl)?;
    let host = url.host_str().ok_or(AppError::InvalidServerUrl)?.to_string();
    match url.scheme() {
        "https" => {}
        // Réseau local seulement. Le jeton y circule en clair : visible par les autres
        // appareils d'un Wi-Fi partagé (faille SL15). Noté au journal, sans rien changer à
        // l'écran.
        "http" if is_local_host(&host) => {
            tracing::warn!("adresse en http:// ({host}) : le jeton circule en clair sur le réseau local, https:// est conseillé");
        }
        "http" => return Err(AppError::InsecureServerUrl),
        _ => return Err(AppError::InvalidServerUrl),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::InvalidServerUrl);
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.as_str().trim_end_matches('/').to_string())
}

fn is_local_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

#[derive(Clone)]
pub struct RommClient {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
    /// Faux pour un client `with_base` (gestionnaire, assets) : son 401 ne dit rien du token
    /// RomM et ne doit jamais déconnecter le joueur.
    romm: bool,
    /// Drapeau « serveur injoignable » de l'état (client de la session seulement) : levé,
    /// `send` répond tout de suite au lieu d'attendre le délai de connexion.
    offline: Option<Arc<AtomicBool>>,
}

impl RommClient {
    pub fn new(base: &str, token: Option<String>) -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            // Un serveur en marche répond en moins d'une seconde ; un NAS éteint ne répond
            // jamais : chaque requête attendait 10 s pour rien.
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| log_err(AppError::Internal, "création du client HTTP", e))?;
        Ok(Self { base: base.to_string(), token, http, romm: true, offline: None })
    }

    /// Même token, autre serveur (gestionnaire, musiques et bruitages).
    /// Le token n'est envoyé qu'à une adresse du même domaine que RomM (ou la même machine) :
    /// une adresse saisie à la main ailleurs ne le reçoit pas (L16).
    pub fn with_base(&self, base: &str) -> Self {
        let token = if same_site(&self.base, base) {
            self.token.clone()
        } else {
            tracing::warn!("adresse hors du domaine de RomM : le token RomM ne lui est pas envoyé");
            None
        };
        Self { base: base.to_string(), token, http: self.http.clone(), romm: false, offline: self.offline.clone() }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base, path.trim_start_matches('/'))
    }

    fn authed(&self, req: RequestBuilder) -> RequestBuilder {
        match &self.token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    /// Requête GET avec délai par défaut (`API_TIMEOUT`) ; à surcharger avec
    /// `.timeout()` pour les appels longs. Les téléchargements de fichiers
    /// utilisent `get_stream` (pas de délai global).
    pub fn get(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.get(self.url(path)).timeout(API_TIMEOUT))
    }

    pub fn get_stream(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.get(self.url(path)))
    }

    pub fn post<B: Serialize + ?Sized>(&self, path: &str, body: &B) -> RequestBuilder {
        self.authed(self.http.post(self.url(path)).json(body).timeout(API_TIMEOUT))
    }

    pub fn patch<B: Serialize + ?Sized>(&self, path: &str, body: &B) -> RequestBuilder {
        self.authed(self.http.patch(self.url(path)).json(body).timeout(API_TIMEOUT))
    }

    pub fn put<B: Serialize + ?Sized>(&self, path: &str, body: &B) -> RequestBuilder {
        self.authed(self.http.put(self.url(path)).json(body).timeout(API_TIMEOUT))
    }

    pub fn delete<B: Serialize + ?Sized>(&self, path: &str, body: &B) -> RequestBuilder {
        self.authed(self.http.delete(self.url(path)).json(body).timeout(API_TIMEOUT))
    }

    /// POST de formulaire (`application/x-www-form-urlencoded`).
    pub fn post_form<B: Serialize + ?Sized>(&self, path: &str, form: &B) -> RequestBuilder {
        self.authed(self.http.post(self.url(path)).form(form).timeout(API_TIMEOUT))
    }

    pub fn post_multipart(&self, path: &str, form: reqwest::multipart::Form) -> RequestBuilder {
        self.authed(self.http.post(self.url(path)).multipart(form))
    }

    /// PUT d'un fichier entier, sans délai global : à fixer selon l'envoi.
    pub fn put_bytes(&self, path: &str, body: Vec<u8>) -> RequestBuilder {
        self.authed(self.http.put(self.url(path)).header(reqwest::header::CONTENT_TYPE, "application/zip").body(body))
    }

    pub fn follow_offline(self, offline: Arc<AtomicBool>) -> Self {
        Self { offline: Some(offline), ..self }
    }

    /// Envoie la requête, ou `ServerUnreachable` tout de suite si le serveur est connu
    /// injoignable (le test de connexion, lui, passe par `send_now`).
    pub async fn send(&self, req: RequestBuilder) -> AppResult<Response> {
        if self.offline.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)) {
            return Err(AppError::ServerUnreachable);
        }
        self.send_now(req).await
    }

    pub async fn send_now(&self, req: RequestBuilder) -> AppResult<Response> {
        let resp = req.send().await.map_err(|e| log_err(AppError::ServerUnreachable, "requête HTTP", error_chain(&e)))?;
        self.check(resp).await
    }

    /// `check_status`, sauf qu'un 401 d'un autre serveur que RomM (gestionnaire, assets)
    /// devient une erreur serveur : seul RomM peut dire que le token RomM est refusé, et
    /// `auth_invalid` renvoie le joueur à l'écran de connexion en effaçant son token.
    pub async fn check(&self, resp: Response) -> AppResult<Response> {
        match check_status(resp).await {
            Err(AppError::AuthInvalid) if !self.romm => {
                tracing::warn!("401 du gestionnaire ou des assets : le token RomM est gardé");
                Err(AppError::Server)
            }
            other => other,
        }
    }

    /// Comme `send`, pour une requête `get_stream` : abandonne si le serveur ne répond pas
    /// (en-têtes) dans les `IDLE_TIMEOUT`. Le corps se lit ensuite avec `read_body` ou avec
    /// son propre délai par morceau.
    pub async fn send_stream(&self, req: RequestBuilder) -> AppResult<Response> {
        send_within(self.send(req), IDLE_TIMEOUT).await
    }

    /// Lecture JSON ; une erreur serveur passagère (5xx) est retentée une fois.
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> AppResult<T> {
        let resp = match self.send(self.get(path)).await {
            Err(AppError::Server) => {
                tokio::time::sleep(Duration::from_secs(1)).await;
                tracing::info!("nouvel essai après une erreur serveur");
                self.send(self.get(path)).await?
            }
            other => other?,
        };
        parse_json(resp).await
    }
}

/// Même machine (même hôte, port ignoré) ou même domaine enregistrable
/// (`romm.exemple.fr` et `manager.exemple.fr`, voir `assets::derive_subdomain`).
/// Une adresse IP n'a pas de domaine : seulement la même adresse.
fn same_site(a: &str, b: &str) -> bool {
    let (Ok(a), Ok(b)) = (Url::parse(a), Url::parse(b)) else { return false };
    match (a.host(), b.host()) {
        (Some(url::Host::Domain(a)), Some(url::Host::Domain(b))) => {
            let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
            if a == b {
                return true;
            }
            match (psl::domain_str(&a), psl::domain_str(&b)) {
                (Some(da), Some(db)) => da == db,
                _ => false,
            }
        }
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Attend une réponse au plus `limit`, sinon serveur injoignable.
async fn send_within(fut: impl std::future::Future<Output = AppResult<Response>>, limit: Duration) -> AppResult<Response> {
    match tokio::time::timeout(limit, fut).await {
        Ok(result) => result,
        Err(_) => Err(log_err(AppError::ServerUnreachable, "requête HTTP", format!("aucune réponse depuis {} s", limit.as_secs()))),
    }
}

/// Lit tout le corps d'une réponse (sauvegarde…), en abandonnant après `IDLE_TIMEOUT` sans
/// recevoir de données. Un gros fichier lent mais qui avance n'est jamais coupé.
pub async fn read_body(resp: Response, what: &str) -> AppResult<Vec<u8>> {
    read_body_within(resp, what, IDLE_TIMEOUT).await
}

async fn read_body_within(resp: Response, what: &str, idle: Duration) -> AppResult<Vec<u8>> {
    use futures_util::StreamExt;
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    loop {
        match tokio::time::timeout(idle, stream.next()).await {
            Err(_) => return Err(log_err(AppError::Download, what, format!("aucune donnée reçue depuis {} s", idle.as_secs()))),
            Ok(None) => return Ok(body),
            Ok(Some(Err(e))) => return Err(log_err(AppError::Download, what, error_chain(&e))),
            Ok(Some(Ok(chunk))) => body.extend_from_slice(&chunk),
        }
    }
}

/// Traduit les statuts d'erreur HTTP en erreurs utilisateur.
pub async fn check_status(resp: Response) -> AppResult<Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let url = resp.url().path().to_string();
    let body = resp.text().await.unwrap_or_default();
    tracing::warn!("HTTP {status} sur {url}: {}", truncate(&body, 300));
    Err(status_error(status, &body))
}

/// Erreur correspondant à un statut HTTP d'échec et au corps de la réponse.
/// Un 401 ne veut dire « token refusé » (`AuthInvalid`, le token est alors oublié) que s'il
/// vient vraiment de RomM, qui répond toujours en JSON (`{"detail": …}`). Un 401 en page HTML
/// vient d'un intermédiaire (proxy, portail) : erreur serveur passagère, le token est gardé.
fn status_error(status: StatusCode, body: &str) -> AppError {
    match status {
        StatusCode::UNAUTHORIZED if serde_json::from_str::<serde_json::Value>(body).is_ok_and(|v| v.get("detail").is_some()) => {
            AppError::AuthInvalid
        }
        StatusCode::UNAUTHORIZED => {
            tracing::warn!("401 qui ne vient pas de RomM (pas de JSON) : proxy ? Le token est gardé");
            AppError::Server
        }
        StatusCode::FORBIDDEN => AppError::Forbidden,
        StatusCode::TOO_MANY_REQUESTS => AppError::RateLimited,
        _ => AppError::Server,
    }
}

pub async fn parse_json<T: DeserializeOwned>(resp: Response) -> AppResult<T> {
    let url = resp.url().path().to_string();
    resp.json::<T>()
        .await
        .map_err(|e| log_err(AppError::Server, &format!("réponse JSON invalide ({url})"), e))
}

/// Message d'erreur avec toutes ses causes (timeout, TLS, DNS…), sans l'URL
/// complète (qui contient l'adresse du serveur).
pub fn error_chain(e: &reqwest::Error) -> String {
    let mut out = String::new();
    if e.is_timeout() {
        out.push_str("[timeout] ");
    }
    if let Some(u) = e.url() {
        out.push_str(u.path());
        out.push_str(": ");
    }
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
    out.push_str(&e.without_url_ref());
    while let Some(s) = src {
        out.push_str(" <- ");
        out.push_str(&s.to_string());
        src = s.source();
    }
    out
}

trait WithoutUrl {
    fn without_url_ref(&self) -> String;
}

impl WithoutUrl for reqwest::Error {
    fn without_url_ref(&self) -> String {
        let s = self.to_string();
        // « error sending request for url (…) » → on retire la parenthèse.
        match s.find(" for url (") {
            Some(i) => s[..i].to_string(),
            None => s,
        }
    }
}

pub fn truncate(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // L6 : un serveur (local) qui accepte la connexion mais ne répond jamais ne bloque pas.
    #[tokio::test]
    async fn silent_server_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // Accepte et garde la connexion ouverte, sans jamais rien envoyer.
        let server = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let client = RommClient::new(&format!("http://{addr}"), None).unwrap();
        let r = send_within(client.send(client.get_stream("api/x")), Duration::from_millis(300)).await;
        assert!(matches!(r, Err(AppError::ServerUnreachable)));
        server.abort();
    }

    // L6 : en-têtes reçus puis plus rien : la lecture du corps abandonne au lieu d'attendre.
    #[tokio::test]
    async fn stalled_body_times_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            // Annonce 100 octets, n'en envoie que 10, puis se tait.
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n0123456789").await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let client = RommClient::new(&format!("http://{addr}"), None).unwrap();
        let resp = send_within(client.send(client.get_stream("api/x")), Duration::from_secs(5)).await.unwrap();
        let r = read_body_within(resp, "test", Duration::from_millis(300)).await;
        assert!(matches!(r, Err(AppError::Download)));
        server.abort();
    }

    // Un 401 en JSON venant du gestionnaire (client `with_base`) ne déconnecte jamais de RomM ;
    // le même 401 venant de RomM, si.
    #[tokio::test]
    async fn manager_401_never_logs_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"detail":"Invalid token"}"#;
                let head = format!("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                sock.write_all(head.as_bytes()).await.unwrap();
                sock.write_all(body.as_bytes()).await.unwrap();
            }
        });
        let romm = RommClient::new(&format!("http://{addr}"), Some("rmm_x".into())).unwrap();
        assert!(matches!(romm.send(romm.get("api/users/me")).await, Err(AppError::AuthInvalid)));
        let manager = romm.with_base(&format!("http://{addr}"));
        assert!(matches!(manager.send(manager.get("api/catalog")).await, Err(AppError::Server)));
        server.abort();
    }

    // Serveur noté injoignable : le client de la session (et ses `with_base`) répond tout de
    // suite sans rien envoyer ; le test de connexion (`send_now`) passe quand même.
    #[tokio::test]
    async fn offline_flag_answers_at_once() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        });
        let flag = Arc::new(AtomicBool::new(true));
        let romm = RommClient::new(&format!("http://{addr}"), Some("rmm_x".into())).unwrap().follow_offline(flag.clone());
        let manager = romm.with_base(&format!("http://{addr}"));
        assert!(matches!(romm.send(romm.get("api/users/me")).await, Err(AppError::ServerUnreachable)));
        assert!(matches!(manager.send(manager.get("api/catalog")).await, Err(AppError::ServerUnreachable)));
        // Le seul accept() du serveur sert au test de connexion : rien n'est parti avant.
        assert!(romm.send_now(romm.get("api/heartbeat")).await.is_ok());
        server.await.unwrap();
    }

    // L16 : le token ne part qu'au même domaine que RomM (ou à la même machine).
    #[test]
    fn token_only_goes_to_the_same_site() {
        assert!(same_site("https://romm.exemple.synology.me", "https://manager.exemple.synology.me"));
        assert!(same_site("https://romm.example.org", "https://assets.example.org"));
        assert!(same_site("http://192.0.2.102:8080", "http://192.0.2.102:5000"));
        assert!(!same_site("https://romm.exemple.synology.me", "https://autre.synology.me"));
        assert!(!same_site("https://romm.example.org", "https://example.com"));
        assert!(!same_site("http://192.0.2.102:8080", "http://192.0.2.50"));
        // Des IP différentes ne partagent jamais un « domaine » (pas de liste des suffixes).
        assert!(!same_site("http://10.0.0.5", "http://192.0.2.5"));
        assert!(!same_site("http://[::1]:8080", "http://[::2]:8080"));
        assert!(same_site("http://[::1]:8080", "http://[::1]:5000"));
        assert!(!same_site("http://romm.example.org", "http://10.0.0.5"));
        let client = RommClient::new("https://romm.example.org", Some("rmm_x".into())).unwrap();
        assert!(client.with_base("https://manager.example.org").token.is_some());
        assert!(client.with_base("https://ailleurs.example.com").token.is_none());
    }

    // L4 : seul un 401 en JSON de RomM est un token refusé ; un 401 en page HTML (proxy) et un
    // 403 ne le sont pas (le token est gardé au démarrage).
    #[test]
    fn only_a_romm_401_rejects_the_token() {
        assert!(matches!(status_error(StatusCode::UNAUTHORIZED, r#"{"detail":"Invalid token"}"#), AppError::AuthInvalid));
        assert!(matches!(status_error(StatusCode::UNAUTHORIZED, "<html><body>401 Authorization Required</body></html>"), AppError::Server));
        assert!(matches!(status_error(StatusCode::UNAUTHORIZED, ""), AppError::Server));
        assert!(matches!(status_error(StatusCode::FORBIDDEN, "<html>403 Forbidden</html>"), AppError::Forbidden));
        assert!(matches!(status_error(StatusCode::BAD_GATEWAY, ""), AppError::Server));
    }

    #[test]
    fn normalize_adds_https_and_strips_slash() {
        assert_eq!(normalize_server_url("romm.example.org/").unwrap(), "https://romm.example.org");
        assert_eq!(normalize_server_url(" https://romm.example.org:8443/ ").unwrap(), "https://romm.example.org:8443");
    }

    #[test]
    fn normalize_rejects_remote_http() {
        assert!(matches!(normalize_server_url("http://romm.example.org"), Err(AppError::InsecureServerUrl)));
    }

    #[test]
    fn normalize_accepts_lan_http() {
        assert_eq!(normalize_server_url("http://192.168.1.20:8080").unwrap(), "http://192.168.1.20:8080");
        assert_eq!(normalize_server_url("http://localhost:3000").unwrap(), "http://localhost:3000");
        assert_eq!(normalize_server_url("http://nas.local").unwrap(), "http://nas.local");
    }

    #[test]
    fn normalize_rejects_garbage() {
        assert!(normalize_server_url("").is_err());
        assert!(normalize_server_url("ftp://x").is_err());
        assert!(normalize_server_url("https://user:pw@x.org").is_err());
    }
}
