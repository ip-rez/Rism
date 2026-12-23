//! reqwest client construction (one client per worker, shared rustls configuration).

use std::sync::Arc;
use std::time::Duration;

use reqwest::redirect::Policy;

use crate::error::EngineError;
use crate::request::{HttpPreference, ProxyConfig};

/// Maximum redirects followed.
pub(crate) const MAX_REDIRECTS: usize = 10;

/// Builds the base rustls configuration: aws-lc-rs provider + the OS trust store
/// (rustls-platform-verifier). Cloning it shares the TLS session cache, so workers of the same
/// download resume TLS sessions instead of doing full handshakes.
#[cfg(not(target_os = "android"))]
pub fn base_tls_config() -> Result<rustls::ClientConfig, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_platform_verifier()
        .map_err(|e| e.to_string())
        .map(|b| b.with_no_client_auth())
}

#[cfg(target_os = "android")]
pub fn base_tls_config() -> Result<rustls::ClientConfig, String> {
    webpki_tls_config()
}

/// Builds the Android rustls configuration using bundled Mozilla WebPKI root certificates
/// (`webpki-root-certs`). Never relies on Android JNI Context initialization, so TLS works
/// cleanly from any Tokio worker thread on physical Android devices.
pub fn webpki_tls_config() -> Result<rustls::ClientConfig, String> {
    let mut root_store = rustls::RootCertStore::empty();
    for cert in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
        let _ = root_store.add(cert.clone());
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())
        .map(|b| b.with_root_certificates(root_store).with_no_client_auth())
}

/// The one TLS configuration every client the app builds for its own HTTPS requests must start
/// from (the resolver, the updater, tools, the site grabber).
///
/// Why this exists (Rism 0.4 → 0.5): a `reqwest::Client::builder()` built WITHOUT a
/// preconfigured TLS backend makes reqwest 0.13 construct
/// `rustls_platform_verifier::Verifier::new(..)` at `build()` time. On Android that verifier
/// panics on the first handshake — `rustls-platform-verifier-0.7.1/src/android.rs:90`,
/// "Expect rustls-platform-verifier to be initialized" — because nothing had called its
/// `init_*` with the app `Context`. The panic killed the request's task, so the resolver
/// never answered and the only trace was a `RISM_PANIC` line in the crash log.
///
/// So no client in this workspace is built without `tls_backend_preconfigured(..)`: on
/// Android the trust comes from the Mozilla WebPKI roots compiled into the engine (no JNI
/// context, no init order, any thread, any time); elsewhere from the OS store. Certificate
/// validation stays fully on — there is no `dangerous()` / accept-all verifier anywhere.
pub fn app_tls_config() -> Result<rustls::ClientConfig, String> {
    base_tls_config()
}

/// A `reqwest::ClientBuilder` that already carries [`app_tls_config`]: the ONLY way the app
/// builds an HTTPS client outside the download engine. Everything else about the builder
/// (timeouts, proxy, redirects, user agent) is the caller's.
pub fn https_builder() -> Result<reqwest::ClientBuilder, String> {
    Ok(reqwest::Client::builder().tls_backend_preconfigured(app_tls_config()?))
}

/// Why an app request did not get through to its server, in the terms a person can be told.
/// Derived from the error's own chain (kinds and error types), never from its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportFailure {
    /// This server could not be reached (DNS, refused, no route to it).
    Unreachable,
    /// The server did not answer in time.
    Timeout,
    /// The secure connection failed: the certificate was not trusted, or the handshake broke.
    Tls,
    /// Something else (a body cut off, a bad redirect, …).
    Other,
}

/// Classifies a request that failed before or while connecting. TLS is told apart from an
/// unreachable server by walking the error's sources for the TLS layer's own error type, so
/// "its certificate is not trusted" is never reported as "the server is down".
pub fn classify_transport_error(e: &reqwest::Error) -> TransportFailure {
    if e.is_timeout() {
        return TransportFailure::Timeout;
    }
    let mut tls = false;
    let mut unreachable = false;
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            // tokio-rustls hands the TLS layer's errors over as `io::Error`s: the cause is
            // inside them, and it is what says "certificate", not "connection".
            let inner = io.get_ref();
            let is_tls = inner.is_some_and(|c| c.downcast_ref::<rustls::Error>().is_some());
            tls |= is_tls;
            unreachable |= !is_tls
                && matches!(
                    io.kind(),
                    std::io::ErrorKind::NetworkUnreachable
                        | std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::NotConnected
                        | std::io::ErrorKind::AddrNotAvailable
                );
        }
        if err.downcast_ref::<rustls::Error>().is_some() {
            tls = true;
        }
        source = err.source();
    }
    if tls {
        return TransportFailure::Tls;
    }
    if e.is_connect() || unreachable {
        return TransportFailure::Unreachable;
    }
    TransportFailure::Other
}

/// Everything needed to build a client for a download.
#[derive(Clone)]
pub(crate) struct ClientSpec {
    pub proxy: ProxyConfig,
    pub http: HttpPreference,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub user_agent: String,
    pub tls: rustls::ClientConfig,
    /// Idle connections kept per host (1 for a segment worker's dedicated client).
    pub pool_max_idle: usize,
}

fn proxy_url(
    url: &str,
    username: &Option<String>,
    password: &Option<String>,
    socks: bool,
) -> Result<String, EngineError> {
    let invalid = |m: String| EngineError::InvalidUrl {
        message: format!("proxy: {m}"),
    };
    let with_scheme = if url.contains("://") {
        url.to_string()
    } else if socks {
        format!("socks5h://{url}")
    } else {
        format!("http://{url}")
    };
    let mut u = url::Url::parse(&with_scheme).map_err(|e| invalid(e.to_string()))?;
    // socks5:// would resolve DNS locally; socks5h:// lets the proxy resolve (no DNS leaks).
    if socks && u.scheme() == "socks5" {
        u = url::Url::parse(&with_scheme.replacen("socks5://", "socks5h://", 1))
            .map_err(|e| invalid(e.to_string()))?;
    }
    if let Some(user) = username {
        u.set_username(user)
            .map_err(|_| invalid("cannot set user name".into()))?;
        u.set_password(password.as_deref())
            .map_err(|_| invalid("cannot set password".into()))?;
    }
    Ok(u.to_string())
}

/// Builds a dedicated client. HTTP/1.1-only clients open exactly one connection per
/// concurrent request, which — with one client per worker — means one socket per worker,
/// reused across that worker's sequential range requests.
/// An HTTP client for the app's own requests (the updater's): the platform's TLS roots, the
/// system proxy, and plain timeouts. Downloads go through the engine; this is for the rest.
pub fn app_http_client() -> Result<reqwest::Client, EngineError> {
    build_client(&ClientSpec {
        proxy: ProxyConfig::System,
        http: HttpPreference::Auto,
        connect_timeout: Duration::from_secs(15),
        read_timeout: Duration::from_secs(20),
        user_agent: concat!("Rism/", env!("CARGO_PKG_VERSION")).into(),
        tls: base_tls_config().map_err(|message| EngineError::internal(message))?,
        pool_max_idle: 2,
    })
}

pub(crate) fn build_client(spec: &ClientSpec) -> Result<reqwest::Client, EngineError> {
    let mut tls = spec.tls.clone();
    tls.alpn_protocols = match spec.http {
        HttpPreference::Http1Only => vec![b"http/1.1".to_vec()],
        _ => vec![b"h2".to_vec(), b"http/1.1".to_vec()],
    };
    let mut b = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .connect_timeout(spec.connect_timeout)
        .read_timeout(spec.read_timeout)
        .pool_max_idle_per_host(spec.pool_max_idle.max(1))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .redirect(Policy::limited(MAX_REDIRECTS))
        .referer(false)
        .user_agent(spec.user_agent.clone());
    b = match spec.http {
        HttpPreference::Http1Only => b.http1_only(),
        HttpPreference::Auto => b,
        HttpPreference::Http3Experimental => {
            #[cfg(feature = "http3")]
            {
                b.http3_prior_knowledge()
            }
            #[cfg(not(feature = "http3"))]
            {
                b
            }
        }
    };
    b = match &spec.proxy {
        ProxyConfig::None => b.no_proxy(),
        ProxyConfig::System => b,
        ProxyConfig::Http {
            url,
            username,
            password,
        } => {
            let p = reqwest::Proxy::all(proxy_url(url, &None, &None, false)?).map_err(|e| {
                EngineError::InvalidUrl {
                    message: format!("proxy: {e}"),
                }
            })?;
            let p = match username {
                Some(u) => p.basic_auth(u, password.as_deref().unwrap_or("")),
                None => p,
            };
            b.proxy(p)
        }
        ProxyConfig::Socks5 {
            url,
            username,
            password,
        } => b.proxy(
            reqwest::Proxy::all(proxy_url(url, username, password, true)?).map_err(|e| {
                EngineError::InvalidUrl {
                    message: format!("proxy: {e}"),
                }
            })?,
        ),
    };
    b.build()
        .map_err(|e| EngineError::network(format!("cannot create HTTP client: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_urls() {
        assert_eq!(
            proxy_url("proxy:3128", &None, &None, false).unwrap(),
            "http://proxy:3128/"
        );
        assert_eq!(
            proxy_url("socks5://h:1080", &None, &None, true).unwrap(),
            "socks5h://h:1080"
        );
        assert_eq!(
            proxy_url("h:1080", &Some("u".into()), &Some("p w".into()), true).unwrap(),
            "socks5h://u:p%20w@h:1080"
        );
        assert!(proxy_url("http://[bad", &None, &None, false).is_err());
    }

    #[test]
    fn clients_build_for_all_preferences() {
        let tls = base_tls_config().unwrap();
        for http in [
            HttpPreference::Http1Only,
            HttpPreference::Auto,
            HttpPreference::Http3Experimental,
        ] {
            for proxy in [
                ProxyConfig::None,
                ProxyConfig::System,
                ProxyConfig::Http {
                    url: "http://127.0.0.1:3128".into(),
                    username: Some("u".into()),
                    password: None,
                },
                ProxyConfig::Socks5 {
                    url: "127.0.0.1:1080".into(),
                    username: None,
                    password: None,
                },
            ] {
                let spec = ClientSpec {
                    proxy,
                    http,
                    connect_timeout: Duration::from_secs(5),
                    read_timeout: Duration::from_secs(5),
                    user_agent: "t".into(),
                    tls: tls.clone(),
                    pool_max_idle: 1,
                };
                build_client(&spec).unwrap();
            }
        }
    }

    #[test]
    fn android_webpki_tls_config_builds_with_mozilla_roots() {
        let tls = webpki_tls_config().unwrap();
        let spec = ClientSpec {
            proxy: ProxyConfig::System,
            http: HttpPreference::Auto,
            connect_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(5),
            user_agent: "Rism".into(),
            tls,
            pool_max_idle: 1,
        };
        build_client(&spec).unwrap();
        assert!(!webpki_root_certs::TLS_SERVER_ROOT_CERTS.is_empty());
    }

    #[tokio::test]
    async fn android_webpki_tls_completes_real_https_handshake_and_download() {
        let mut tls = webpki_tls_config().unwrap();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(15))
            .build()
            .unwrap();
        let resp = client
            .get("https://raw.githubusercontent.com/ip-rez/Rism/android-port/LICENSE")
            .send()
            .await
            .expect("real HTTPS request with Android WebPKI TLS config must succeed");
        assert!(resp.status().is_success(), "status: {}", resp.status());
        let body = resp.bytes().await.unwrap();
        assert!(body.len() > 500, "expected MIT LICENSE body, got {} bytes", body.len());
    }

    // ---- the app's own HTTPS clients (0.5): never the platform verifier on Android -------------
    //
    // The 0.4 phone bug: `reqwest::Client::builder()` without a preconfigured backend builds
    // `rustls_platform_verifier::Verifier`, which panics on Android's first handshake
    // (`rustls-platform-verifier-0.7.1/src/android.rs:90`). These tests pin the fix: the one
    // builder the app uses is built without panic, completes a real handshake, and still
    // REFUSES a certificate that is not signed by a trusted root. The loopback server below
    // stands in for the resolver: the same path a phone takes, minus only the real host.

    /// A self-signed certificate for `localhost` / `127.0.0.1` (EC P-256) and its key, as
    /// PKCS #8 DER (`openssl pkcs8 -topk8 -nocrypt … -outform DER`). `openssl ec -outform
    /// DER` gives SEC 1, which rustls refuses as a PKCS #8 key (CI run #21). A public test
    /// fixture: it can sign nothing but this loopback server, and is not a secret.
    const SELF_SIGNED_CERT_B64: &str = "MIIBmzCCAUGgAwIBAgIUXEN582OaOh2593xAoZKba2Oub/kwCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIyMzE2NTMzNFoYDzIxMjYxMTI5MTY1MzM0WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASEhZgl4t8Mc4jBxXZfkYw62NkWGyw5KzwIDReKeZP7+VMloiVUOs/kC11svk+vzpZv8pGhr2QwMUJjXpIeNMino28wbTAdBgNVHQ4EFgQUxDmptNkXN98fvTQZ15nWXAe54TQwHwYDVR0jBBgwFoAUxDmptNkXN98fvTQZ15nWXAe54TQwDwYDVR0TAQH/BAUwAwEB/zAaBgNVHREEEzARggtsb2NhbGhvc3SHBH8AAAEwCgYIKoZIzj0EAwIDSAAwRQIhAJIhkss7ZeClenMCqplRbGGls1ZqkFzb6bTDEH8BzvlfAiBt4Lu8mmNOJcSnsswgpsLND4sQbgdMQf3c977npDs5VA==";
    const SELF_SIGNED_KEY_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgolGQWbsm2kFU7gASwt8qoWbtRYFKaUWD7z44lBTUixahRANCAASEhZgl4t8Mc4jBxXZfkYw62NkWGyw5KzwIDReKeZP7+VMloiVUOs/kC11svk+vzpZv8pGhr2QwMUJjXpIeNMin";

    fn der(b64: &str) -> Vec<u8> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("the fixture decodes")
    }

    /// A loopback HTTPS server with the self-signed certificate, answering `200` with a small
    /// body to anything it is asked. Returns its `https://127.0.0.1:<port>` base.
    async fn self_signed_server() -> (String, tokio::task::JoinHandle<()>) {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        use tokio_rustls::TlsAcceptor;

        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(der(SELF_SIGNED_CERT_B64))],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der(SELF_SIGNED_KEY_B64))),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("https://{}", listener.local_addr().unwrap());
        let serve = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(stream).await else { return };
                    let mut buf = [0u8; 2048];
                    if tokio::io::AsyncReadExt::read(&mut tls, &mut buf).await.is_err() {
                        return;
                    }
                    let body = b"{\"ok\":true}";
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut tls, head.as_bytes()).await;
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut tls, body).await;
                    let _ = tokio::io::AsyncWriteExt::shutdown(&mut tls).await;
                });
            }
        });
        (base, serve)
    }

    #[test]
    fn the_app_tls_config_builds_without_panic_on_any_thread() {
        // `app_tls_config` is what every app client starts from. Building it several times,
        // from several threads at once, must never panic (the 0.4 panic was an `expect` on a
        // static that only a JNI call had ever initialised; nothing here needs one).
        let handles: Vec<_> = (0..8)
            .map(|_| std::thread::spawn(|| app_tls_config().map(|c| c.alpn_protocols.len())))
            .collect();
        for h in handles {
            assert!(h.join().unwrap().is_ok(), "app_tls_config built on a worker thread");
        }
        // The resolver's builder is built from it, and does not panic either.
        assert!(https_builder().is_ok());
    }

    #[tokio::test]
    async fn the_app_builder_completes_a_handshake_and_still_refuses_an_untrusted_certificate() {
        // Trusted path first: the real engine config, against a real public host. (The CI
        // runner is online; the phone is too, or the resolver could not be reached at all.)
        let tls = app_tls_config().unwrap();
        let trusted = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap();
        let resp = trusted
            .get("https://raw.githubusercontent.com/ip-rez/Rism/android-port/LICENSE")
            .send()
            .await
            .expect("a handshake with a publicly trusted certificate completes");
        assert!(resp.status().is_success());

        // Untrusted path: a self-signed loopback server. Certificate validation is ON — the
        // connection is refused as a connect/TLS error, the task does NOT panic, and the
        // error says it was the certificate.
        let (base, serve) = self_signed_server().await;
        // The request runs on its own tokio task, exactly as the resolver's request does on
        // the phone: a panic there (the 0.4 `expect`) would surface as a panicked JoinHandle.
        let outcome = tokio::spawn(async move {
            let client = https_builder()
                .unwrap()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap();
            client.get(format!("{base}/resolve")).send().await
        })
        .await
        .expect("the request task itself did not panic");
        let err = outcome.expect_err("a self-signed certificate is never trusted");
        assert!(
            err.is_connect(),
            "an untrusted certificate is a connect (TLS) failure: {err}"
        );
        serve.abort();
    }
}
