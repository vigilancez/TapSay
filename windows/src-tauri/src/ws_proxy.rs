//! Unified proxy & outbound network helpers (WebSocket + HTTP, HTTP & SOCKS5).
//!
//! - Supports explicit manual HTTP CONNECT (`http://host:port`) and SOCKS5 (`socks5://host:port`)
//!   tunnels for WebSocket clients (`connect_ws`).
//! - Supports BOTH HTTP and SOCKS5 proxies for `reqwest` HTTP clients (`build_http_client`):
//!   HTTP proxies go directly to `reqwest::Proxy::all`, while SOCKS5 proxies route through
//!   a lightweight in-process loopback HTTP-CONNECT-to-SOCKS5 bridge (zero extra crates).
//! - Always bypasses the proxy for loopback targets (`127.0.0.1`, `localhost`, `[::1]`) so
//!   local models (whisper.cpp, Ollama, LM Studio) never break when global proxy is enabled.

use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::client::{Request, Response};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProxyScheme {
    Http,
    Socks5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedProxy {
    scheme: ProxyScheme,
    host: String,
    port: u16,
    auth: Option<(String, String)>,
}

/// Returns true if `host` refers to the local machine (loopback).
pub fn is_loopback_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    h == "localhost"
        || h == "::1"
        || h == "0.0.0.0"
        || h == "127.0.0.1"
        || h.starts_with("127.")
}

/// Extracts host from an `http(s)://` or `ws(s)://` URL to test loopback bypass.
pub fn is_loopback_url(url: &str) -> bool {
    let trimmed = url.trim();
    let rest = trimmed
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(trimmed);
    let authority = rest.split('/').next().unwrap_or(rest);
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        inner.split(']').next().unwrap_or(inner)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    is_loopback_host(host)
}

/// Combines a selected protocol (`"http"` or `"socks5"`) with a user-entered proxy address.
/// If `raw` already specifies a scheme (`http://`, `https://`, `socks5://`, `socks5h://`),
/// the explicit scheme in `raw` wins.
pub fn resolve_proxy_url(proxy_type: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        return trimmed.to_string();
    }
    if proxy_type.trim().eq_ignore_ascii_case("socks5") {
        format!("socks5://{trimmed}")
    } else {
        format!("http://{trimmed}")
    }
}

/// Masks embedded credentials (`user:pass@`) before surfacing a proxy URL in logs or UI errors.
pub fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((s, r)) => (Some(s), r),
        None => (None, trimmed),
    };
    let (authority, suffix) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let safe_auth = match authority.rsplit_once('@') {
        Some((_, host_port)) => format!("***@{host_port}"),
        None => authority.to_string(),
    };
    match scheme {
        Some(s) => format!("{s}://{safe_auth}{suffix}"),
        None => format!("{safe_auth}{suffix}"),
    }
}

/// Strips embedded credentials (`user:pass@`) from a proxy URL while keeping scheme and `host:port`,
/// used when exporting settings backups without credentials.
pub fn strip_proxy_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((s, r)) => (Some(s), r),
        None => (None, trimmed),
    };
    let (authority, suffix) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let clean_auth = match authority.rsplit_once('@') {
        Some((_, host_port)) => host_port,
        None => authority,
    };
    match scheme {
        Some(s) => format!("{s}://{clean_auth}{suffix}"),
        None => format!("{clean_auth}{suffix}"),
    }
}

fn parse_proxy(raw: &str) -> anyhow::Result<ParsedProxy> {
    let trimmed = raw.trim();
    let safe = redact_proxy_url(trimmed);
    anyhow::ensure!(!trimmed.is_empty(), "代理地址为空");
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("http://") {
        (ProxyScheme::Http, r)
    } else if trimmed.starts_with("https://") {
        anyhow::bail!("暂不支持 HTTPS 加密代理，请改用 HTTP 或 SOCKS5 代理：{safe}");
    } else if let Some(r) = trimmed.strip_prefix("socks5://") {
        (ProxyScheme::Socks5, r)
    } else if let Some(r) = trimmed.strip_prefix("socks5h://") {
        (ProxyScheme::Socks5, r)
    } else if trimmed.contains("://") {
        anyhow::bail!("不支持的代理协议（仅支持 HTTP 或 SOCKS5）：{safe}");
    } else {
        (ProxyScheme::Http, trimmed)
    };

    let authority = rest.split('/').next().unwrap_or(rest);
    let (auth, host_port) = match authority.rsplit_once('@') {
        Some((creds, hp)) => {
            let (u, p) = creds.split_once(':').unwrap_or((creds, ""));
            (Some((u.to_string(), p.to_string())), hp)
        }
        None => (None, authority),
    };

    let (host, port_str) = if host_port.starts_with('[') {
        let end = host_port
            .find(']')
            .ok_or_else(|| anyhow::anyhow!("代理地址格式错误：{safe}"))?;
        let h = &host_port[1..end];
        let p = host_port[end + 1..]
            .strip_prefix(':')
            .ok_or_else(|| anyhow::anyhow!("代理地址缺少端口：{safe}"))?;
        (h.to_string(), p)
    } else {
        let (h, p) = host_port.rsplit_once(':').ok_or_else(|| {
            anyhow::anyhow!("代理地址缺少端口（例如 127.0.0.1:7890）：{safe}")
        })?;
        (h.to_string(), p)
    };
    let port: u16 = port_str
        .parse()
        .map_err(|_| anyhow::anyhow!("代理端口无效：{port_str}"))?;
    anyhow::ensure!(!host.is_empty(), "代理主机名为空");
    Ok(ParsedProxy {
        scheme,
        host,
        port,
        auth,
    })
}

// ------------------------------------------------------------------ SOCKS5 HTTP bridge

struct Socks5Bridge {
    port: u16,
    upstream: RwLock<ParsedProxy>,
}

static SOCKS5_BRIDGE: OnceLock<Socks5Bridge> = OnceLock::new();

fn ensure_socks5_http_bridge(proxy: ParsedProxy) -> anyhow::Result<u16> {
    if let Some(existing) = SOCKS5_BRIDGE.get() {
        *existing.upstream.write().unwrap() = proxy;
        return Ok(existing.port);
    }

    let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    std_listener.set_nonblocking(true)?;
    let port = std_listener.local_addr()?.port();
    let listener = TcpListener::from_std(std_listener)?;

    let bridge = SOCKS5_BRIDGE.get_or_init(|| Socks5Bridge {
        port,
        upstream: RwLock::new(proxy.clone()),
    });
    *bridge.upstream.write().unwrap() = proxy;
    if bridge.port != port {
        // Another thread initialized first; drop our unused listener.
        return Ok(bridge.port);
    }

    tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                if let Err(e) = handle_bridge_client(client).await {
                    crate::log::warn(&format!("socks5 http bridge error: {e:#}"));
                }
            });
        }
    });

    Ok(port)
}

fn parse_host_port(authority: &str, default_port: u16) -> anyhow::Result<(String, u16)> {
    let trimmed = authority.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end = rest
            .find(']')
            .ok_or_else(|| anyhow::anyhow!("invalid IPv6 authority: {trimmed}"))?;
        let host = rest[..end].to_string();
        let port = match rest[end + 1..].strip_prefix(':') {
            Some(p) => p.parse::<u16>()?,
            None => default_port,
        };
        Ok((host, port))
    } else if let Some((h, p)) = trimmed.rsplit_once(':') {
        Ok((h.to_string(), p.parse::<u16>()?))
    } else {
        Ok((trimmed.to_string(), default_port))
    }
}

async fn handle_bridge_client(mut client: TcpStream) -> anyhow::Result<()> {
    let proxy = SOCKS5_BRIDGE
        .get()
        .ok_or_else(|| anyhow::anyhow!("socks5 bridge not initialized"))?
        .upstream
        .read()
        .unwrap()
        .clone();

    let mut head_buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        let n = client.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        head_buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = head_buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        anyhow::ensure!(head_buf.len() <= 16_384, "proxy request header too large");
    };

    let head_str = String::from_utf8_lossy(&head_buf[..header_end]);
    let mut lines = head_str.split("\r\n");
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let version = parts.next().unwrap_or("HTTP/1.1");

    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = parse_host_port(target, 443)?;
        let upstream_res = async {
            let tcp = TcpStream::connect((proxy.host.as_str(), proxy.port)).await?;
            socks5_tunnel(tcp, &host, port, proxy.auth.as_ref()).await
        }
        .await;
        let mut upstream = match upstream_res {
            Ok(s) => s,
            Err(e) => {
                let _ = client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                    .await;
                return Err(e);
            }
        };
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        if head_buf.len() > header_end {
            upstream.write_all(&head_buf[header_end..]).await?;
        }
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        return Ok(());
    }

    // Plain HTTP absolute-URI proxy request: `POST http://host:port/path HTTP/1.1`
    let after_scheme = target
        .strip_prefix("http://")
        .ok_or_else(|| anyhow::anyhow!("unsupported plain proxy target: {target}"))?;
    let (authority, path) = match after_scheme.find('/') {
        Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
        None => (after_scheme, "/"),
    };
    let (host, port) = parse_host_port(authority, 80)?;
    let upstream_res = async {
        let tcp = TcpStream::connect((proxy.host.as_str(), proxy.port)).await?;
        socks5_tunnel(tcp, &host, port, proxy.auth.as_ref()).await
    }
    .await;
    let mut upstream = match upstream_res {
        Ok(s) => s,
        Err(e) => {
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Err(e);
        }
    };

    let mut rewritten = format!("{method} {path} {version}\r\n");
    for line in lines {
        if line.is_empty() {
            break;
        }
        if line.to_ascii_lowercase().starts_with("proxy-connection:") {
            continue;
        }
        rewritten.push_str(line);
        rewritten.push_str("\r\n");
    }
    rewritten.push_str("\r\n");
    upstream.write_all(rewritten.as_bytes()).await?;
    if head_buf.len() > header_end {
        upstream.write_all(&head_buf[header_end..]).await?;
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Ok(())
}

/// Builds a `reqwest::Client` that routes through `proxy_url` (HTTP or SOCKS5) unless
/// `proxy_url` is empty or `target_url` points to a loopback address (`127.0.0.1`/`localhost`).
pub fn build_http_client(
    timeout: Duration,
    proxy_url: &str,
    target_url: &str,
    user_agent: Option<&str>,
) -> anyhow::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder().timeout(timeout);
    if let Some(ua) = user_agent {
        builder = builder.user_agent(ua);
    }
    let proxy_trimmed = proxy_url.trim();
    if proxy_trimmed.is_empty() || is_loopback_url(target_url) {
        builder = builder.no_proxy();
    } else {
        let parsed = parse_proxy(proxy_trimmed)?;
        match parsed.scheme {
            ProxyScheme::Http => {
                let normalized = if proxy_trimmed.starts_with("http://") {
                    proxy_trimmed.to_string()
                } else {
                    format!("http://{proxy_trimmed}")
                };
                builder = builder.proxy(reqwest::Proxy::all(&normalized)?);
            }
            ProxyScheme::Socks5 => {
                let bridge_port = ensure_socks5_http_bridge(parsed)?;
                builder =
                    builder.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{bridge_port}"))?);
            }
        }
    }
    Ok(builder.build()?)
}

fn target_host_port(req: &Request) -> anyhow::Result<(String, u16)> {
    let uri = req.uri();
    let host = uri
        .host()
        .ok_or_else(|| anyhow::anyhow!("目标 WebSocket 地址缺少主机名"))?
        .to_string();
    let port = uri.port_u16().unwrap_or_else(|| {
        if uri.scheme_str() == Some("ws") {
            80
        } else {
            443
        }
    });
    Ok((host, port))
}

async fn http_connect_tunnel(
    mut stream: TcpStream,
    target_host: &str,
    target_port: u16,
    auth: Option<&(String, String)>,
) -> anyhow::Result<TcpStream> {
    let mut req = format!(
        "CONNECT {target_host}:{target_port} HTTP/1.1\r\nHost: {target_host}:{target_port}\r\n"
    );
    if let Some((user, pass)) = auth {
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(format!("{user}:{pass}").as_bytes());
        req.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await?;

    let mut resp = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while resp.len() < 8192 {
        let n = stream.read(&mut byte).await?;
        if n == 0 {
            anyhow::bail!("代理服务器在 CONNECT 握手期间关闭了连接");
        }
        resp.push(byte[0]);
        if resp.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header_str = String::from_utf8_lossy(&resp);
    let status_line = header_str.lines().next().unwrap_or("");
    if !status_line.starts_with("HTTP/1.") || !status_line.contains(" 200") {
        anyhow::bail!("HTTP 代理握手失败：{status_line}");
    }
    Ok(stream)
}

async fn socks5_tunnel(
    mut stream: TcpStream,
    target_host: &str,
    target_port: u16,
    auth: Option<&(String, String)>,
) -> anyhow::Result<TcpStream> {
    if auth.is_some() {
        stream.write_all(&[0x05, 0x02, 0x00, 0x02]).await?;
    } else {
        stream.write_all(&[0x05, 0x01, 0x00]).await?;
    }
    let mut reply = [0u8; 2];
    stream.read_exact(&mut reply).await?;
    anyhow::ensure!(reply[0] == 0x05, "SOCKS5 代理版本不匹配");
    match reply[1] {
        0x00 => {}
        0x02 => {
            let (user, pass) =
                auth.ok_or_else(|| anyhow::anyhow!("SOCKS5 代理需要用户名和密码"))?;
            let ub = user.as_bytes();
            let pb = pass.as_bytes();
            anyhow::ensure!(ub.len() <= 255 && pb.len() <= 255, "SOCKS5 认证信息过长");
            let mut pkt = Vec::with_capacity(3 + ub.len() + pb.len());
            pkt.push(0x01);
            pkt.push(ub.len() as u8);
            pkt.extend_from_slice(ub);
            pkt.push(pb.len() as u8);
            pkt.extend_from_slice(pb);
            stream.write_all(&pkt).await?;
            let mut auth_resp = [0u8; 2];
            stream.read_exact(&mut auth_resp).await?;
            anyhow::ensure!(auth_resp[1] == 0x00, "SOCKS5 代理认证失败");
        }
        0xFF => anyhow::bail!("SOCKS5 代理拒绝了认证方式"),
        other => anyhow::bail!("SOCKS5 代理返回不支持的认证方式：{other:#x}"),
    }

    let hb = target_host.as_bytes();
    anyhow::ensure!(hb.len() <= 255, "目标域名过长");
    let mut req = Vec::with_capacity(7 + hb.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, hb.len() as u8]);
    req.extend_from_slice(hb);
    req.extend_from_slice(&target_port.to_be_bytes());
    stream.write_all(&req).await?;

    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await?;
    anyhow::ensure!(
        head[0] == 0x05 && head[1] == 0x00,
        "SOCKS5 代理连接目标失败（错误码 {:#x}）",
        head[1]
    );
    match head[3] {
        0x01 => {
            let mut buf = [0u8; 6];
            stream.read_exact(&mut buf).await?;
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            let mut buf = vec![0u8; len[0] as usize + 2];
            stream.read_exact(&mut buf).await?;
        }
        0x04 => {
            let mut buf = [0u8; 18];
            stream.read_exact(&mut buf).await?;
        }
        _ => anyhow::bail!("SOCKS5 返回未知地址类型"),
    }
    Ok(stream)
}

/// Connects a WebSocket directly or through an explicit HTTP / SOCKS5 proxy.
/// Loopback target hosts always bypass the proxy.
pub async fn connect_ws(
    req: Request,
    proxy_url: &str,
    timeout: Duration,
) -> anyhow::Result<(WsStream, Response)> {
    let proxy_trimmed = proxy_url.trim();
    let (target_host, target_port) = target_host_port(&req)?;
    if proxy_trimmed.is_empty() || is_loopback_host(&target_host) {
        let res = tokio::time::timeout(timeout, tokio_tungstenite::connect_async(req))
            .await
            .map_err(|_| anyhow::anyhow!("connect timed out"))??;
        return Ok(res);
    }

    let proxy = parse_proxy(proxy_trimmed)?;
    let fut = async move {
        let tcp = TcpStream::connect((proxy.host.as_str(), proxy.port))
            .await
            .map_err(|e| anyhow::anyhow!("连不上代理 {}:{}（{e}）", proxy.host, proxy.port))?;
        let tunneled = match proxy.scheme {
            ProxyScheme::Http => {
                http_connect_tunnel(tcp, &target_host, target_port, proxy.auth.as_ref()).await?
            }
            ProxyScheme::Socks5 => {
                socks5_tunnel(tcp, &target_host, target_port, proxy.auth.as_ref()).await?
            }
        };
        let res =
            tokio_tungstenite::client_async_tls_with_config(req, tunneled, None, None).await?;
        Ok::<_, anyhow::Error>(res)
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| anyhow::anyhow!("通过代理连接超时"))?
}

/// Tests proxy reachability and tunnel handshake latency against a public HTTPS port.
pub async fn test_proxy(proxy_url: &str) -> anyhow::Result<u64> {
    let proxy = parse_proxy(proxy_url)?;
    let started = Instant::now();
    let fut = async move {
        let tcp = TcpStream::connect((proxy.host.as_str(), proxy.port))
            .await
            .map_err(|e| anyhow::anyhow!("连不上代理 {}:{}（{e}）", proxy.host, proxy.port))?;
        let mut tunneled = match proxy.scheme {
            ProxyScheme::Http => {
                http_connect_tunnel(tcp, "www.gstatic.com", 443, proxy.auth.as_ref()).await?
            }
            ProxyScheme::Socks5 => {
                socks5_tunnel(tcp, "www.gstatic.com", 443, proxy.auth.as_ref()).await?
            }
        };
        let _ = tunneled.shutdown().await;
        Ok::<_, anyhow::Error>(started.elapsed().as_millis() as u64)
    };
    tokio::time::timeout(Duration::from_secs(6), fut)
        .await
        .map_err(|_| anyhow::anyhow!("代理握手超时（6 秒）"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_bare_address_with_selected_protocol() {
        assert_eq!(
            resolve_proxy_url("http", "127.0.0.1:7890"),
            "http://127.0.0.1:7890"
        );
        assert_eq!(
            resolve_proxy_url("socks5", "127.0.0.1:1080"),
            "socks5://127.0.0.1:1080"
        );
        // Explicit scheme always wins.
        assert_eq!(
            resolve_proxy_url("http", "socks5://127.0.0.1:1080"),
            "socks5://127.0.0.1:1080"
        );
    }

    #[test]
    fn parses_http_and_bare_proxy_urls() {
        let p = parse_proxy("http://127.0.0.1:7890").unwrap();
        assert_eq!(p.scheme, ProxyScheme::Http);
        assert_eq!(p.host, "127.0.0.1");
        assert_eq!(p.port, 7890);
        assert!(p.auth.is_none());

        let bare = parse_proxy("127.0.0.1:7890").unwrap();
        assert_eq!(bare, p);
    }

    #[test]
    fn parses_socks5_and_credentials() {
        let p = parse_proxy("socks5://alice:secret@127.0.0.1:1080/").unwrap();
        assert_eq!(p.scheme, ProxyScheme::Socks5);
        assert_eq!(p.host, "127.0.0.1");
        assert_eq!(p.port, 1080);
        assert_eq!(p.auth, Some(("alice".into(), "secret".into())));
    }

    #[test]
    fn detects_loopback_urls_for_bypass() {
        assert!(is_loopback_url(
            "http://127.0.0.1:8080/v1/audio/transcriptions"
        ));
        assert!(is_loopback_url("http://localhost:11434/v1"));
        assert!(is_loopback_url("http://[::1]:8080/v1"));
        assert!(!is_loopback_url("https://api.openai.com/v1"));
        assert!(!is_loopback_url("wss://api.deepgram.com/v1/listen"));
    }

    #[test]
    fn rejects_missing_port_or_unknown_scheme() {
        assert!(parse_proxy("http://127.0.0.1").is_err());
        assert!(parse_proxy("ftp://127.0.0.1:21").is_err());
        let err = parse_proxy("https://alice:s3cr3t@127.0.0.1:7890")
            .unwrap_err()
            .to_string();
        assert!(err.contains("HTTPS"));
        assert!(!err.contains("s3cr3t"));
    }

    #[test]
    fn strips_proxy_credentials_cleanly() {
        assert_eq!(
            strip_proxy_credentials("http://alice:s3cr3t@127.0.0.1:7890"),
            "http://127.0.0.1:7890"
        );
        assert_eq!(
            strip_proxy_credentials("socks5://bob:pw@proxy.example.com:1080/"),
            "socks5://proxy.example.com:1080/"
        );
        assert_eq!(
            strip_proxy_credentials("alice:pw@127.0.0.1:7890"),
            "127.0.0.1:7890"
        );
        assert_eq!(
            strip_proxy_credentials("127.0.0.1:7890"),
            "127.0.0.1:7890"
        );
    }

    #[test]
    fn redacts_proxy_credentials_in_errors() {
        assert_eq!(
            redact_proxy_url("socks5://alice:s3cr3t@127.0.0.1:1080"),
            "socks5://***@127.0.0.1:1080"
        );
        assert_eq!(
            redact_proxy_url("http://127.0.0.1:7890"),
            "http://127.0.0.1:7890"
        );
        let err = parse_proxy("http://alice:s3cr3t@127.0.0.1")
            .unwrap_err()
            .to_string();
        assert!(!err.contains("s3cr3t"));
        assert!(err.contains("***@127.0.0.1"));
    }

    #[tokio::test]
    async fn socks5_http_bridge_forwards_connect_through_socks5() {
        // Spin up an in-process mock SOCKS5 server that speaks RFC 1928 and returns "OK" on tunnel.
        let mock_socks = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socks_port = mock_socks.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = mock_socks.accept().await {
                let mut greet = [0u8; 3];
                let _ = s.read_exact(&mut greet).await;
                let _ = s.write_all(&[0x05, 0x00]).await;
                let mut head = [0u8; 5];
                let _ = s.read_exact(&mut head).await;
                let dom_len = head[4] as usize;
                let mut rest = vec![0u8; dom_len + 2];
                let _ = s.read_exact(&mut rest).await;
                // Reply success (IPv4 0.0.0.0:0)
                let _ = s
                    .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                    .await;
                let mut ping = [0u8; 4];
                if s.read_exact(&mut ping).await.is_ok() {
                    let _ = s.write_all(b"PONG").await;
                }
            }
        });

        let bridge_port =
            ensure_socks5_http_bridge(parse_proxy(&format!("socks5://127.0.0.1:{socks_port}")).unwrap())
                .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", bridge_port))
            .await
            .unwrap();
        client
            .write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
            .await
            .unwrap();
        let mut resp = [0u8; 39];
        client.read_exact(&mut resp).await.unwrap();
        assert!(String::from_utf8_lossy(&resp).starts_with("HTTP/1.1 200"));
        client.write_all(b"PING").await.unwrap();
        let mut pong = [0u8; 4];
        client.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"PONG");
    }
}
