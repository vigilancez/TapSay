//! LAN microphone bridge (the PC half of "phone as a wireless microphone").
//!
//! Transport: plain TCP/WebSocket inside the LAN, with its own end-to-end layer on top:
//!   * pairing secret: 32 random bytes handed to the phone out of band, in the QR code;
//!   * handshake: the PC sends an 8-byte random nonce, the phone proves it holds the
//!     secret with an HMAC-SHA256 over (nonce || pair id);
//!   * audio: every frame is AES-256-GCM sealed, nonce = nonce(8) || counter(4), so the
//!     Wi-Fi sees nothing but ciphertext and replays are rejected by the counter.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha256;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::config::Config;
use crate::engine::{Msg, RemoteMsg};
use crate::log;
use crate::state::Shared;

pub const SERVICE_TYPE: &str = "_tapsay._tcp.local.";
/// Application-level frame kinds inside the encrypted payload.
const KIND_START: u8 = 1;
const KIND_STOP: u8 = 2;
const KIND_CANCEL: u8 = 3;
const KIND_PCM: u8 = 4;
const KIND_TEXT: u8 = 5;

pub struct LanHandle {
    task: tauri::async_runtime::JoinHandle<()>,
    shutdown_tx: watch::Sender<bool>,
    daemon: Option<mdns_sd::ServiceDaemon>,
    pub port: u16,
}

impl Drop for LanHandle {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        self.task.abort();
        if let Some(daemon) = self.daemon.take() {
            let _ = daemon.shutdown();
        }
    }
}

// ------------------------------------------------------------------ secret & crypto

pub fn new_secret() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    B64.encode(bytes)
}

pub fn decode_secret(s: &str) -> Option<Vec<u8>> {
    let bytes = B64.decode(s.trim()).ok()?;
    if bytes.len() == 32 {
        Some(bytes)
    } else {
        None
    }
}

fn derive_key(secret: &[u8], purpose: &str) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("hmac accepts any key");
    mac.update(b"tapsay/v1/");
    mac.update(purpose.as_bytes());
    mac.finalize().into_bytes().into()
}

fn compute_proof(auth_key: &[u8; 32], nonce: &[u8], pair_id: &str) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(auth_key).expect("hmac accepts any key");
    mac.update(nonce);
    mac.update(pair_id.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

fn open(cipher: &Aes256Gcm, nonce: &[u8; 12], cipher_text: &[u8]) -> Option<Vec<u8>> {
    cipher.decrypt(Nonce::from_slice(nonce), cipher_text).ok()
}

// ------------------------------------------------------------------ pairing info

/// Picks the IPv4 address a phone on the same Wi-Fi can actually reach.
///
/// A plain "which interface has the default route" trick is not good enough: with a VPN
/// such as Tailscale installed it can hand back a 100.64/10 address that no phone can
/// route to. Only RFC1918 LAN addresses are advertised.
pub fn local_ipv4() -> Option<String> {
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        let mut candidates: Vec<std::net::Ipv4Addr> = interfaces
            .iter()
            .filter(|i| !i.is_loopback())
            .filter_map(|i| match &i.addr {
                if_addrs::IfAddr::V4(v4) => Some(v4.ip),
                _ => None,
            })
            .filter(is_lan_ipv4)
            .collect();
        // Prefer 192.168/16, then 10/8, then 172.16/12: the order a home/office LAN is
        // most likely to use, and the order most likely to match the QR code's host.
        candidates.sort_by_key(|ip| {
            let o = ip.octets();
            match o[0] {
                192 => 0,
                10 => 1,
                _ => 2,
            }
        });
        if let Some(ip) = candidates.first() {
            return Some(ip.to_string());
        }
    }
    // Fallback: let the OS pick a source address for an outbound route.
    for probe in ["8.8.8.8:80", "10.255.255.255:1", "192.168.255.255:1"] {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(probe).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    let ip = addr.ip();
                    if !ip.is_loopback() && !ip.is_unspecified() {
                        return Some(ip.to_string());
                    }
                }
            }
        }
    }
    None
}

fn is_lan_ipv4(ip: &std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    // RFC1918 only. This deliberately excludes 100.64/10 (Tailscale/CGNAT),
    // 169.254/16 (link-local) and everything public.
    (o[0] == 10)
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 172 && (16..=31).contains(&o[1]))
}

pub fn pair_url(cfg: &Config) -> String {
    let host = resolve_host(cfg).unwrap_or_default();
    format!(
        "tapsay://pair?v=1&id={}&h={}&p={}&k={}",
        cfg.pair_id, host, cfg.lan_port, cfg.pair_secret
    )
}

/// One address the QR code / mDNS could advertise.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LanAddress {
    pub ip: String,
    /// Interface name as Windows reports it, e.g. "以太网" or "Tailscale".
    pub name: String,
    /// "lan" | "tailscale" | "other"
    pub kind: &'static str,
}

/// 100.64.0.0/10 — CGNAT, which is what Tailscale hands out.
fn is_cgnat_ipv4(ip: &std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

/// Every non-loopback IPv4 we could hand out, best-first: a real LAN address, then a
/// Tailscale one, then anything else (public / link-local, which a phone normally cannot
/// reach but the user may still want to see).
pub fn candidates() -> Vec<LanAddress> {
    let mut out: Vec<LanAddress> = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if iface.is_loopback() {
                continue;
            }
            let if_addrs::IfAddr::V4(v4) = &iface.addr else {
                continue;
            };
            let ip = v4.ip;
            let text = ip.to_string();
            if out.iter().any(|a| a.ip == text) {
                continue;
            }
            let kind = if is_lan_ipv4(&ip) {
                "lan"
            } else if is_cgnat_ipv4(&ip) {
                "tailscale"
            } else {
                "other"
            };
            out.push(LanAddress {
                ip: text,
                name: iface.name.clone(),
                kind,
            });
        }
    }
    out.sort_by_key(|a| match a.kind {
        "lan" => 0,
        "tailscale" => 1,
        _ => 2,
    });
    out
}

/// The address to advertise: the user's explicit pick when that interface still exists,
/// otherwise the automatic choice.
pub fn resolve_host(cfg: &Config) -> Option<String> {
    let picked = cfg.lan_host.trim();
    if !picked.is_empty() {
        if candidates().iter().any(|a| a.ip == picked) {
            return Some(picked.to_string());
        }
        log::warn(&format!(
            "configured LAN address {picked} is no longer present, using the automatic choice"
        ));
    }
    local_ipv4()
}

pub fn qr_svg(data: &str) -> anyhow::Result<String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::new(data.as_bytes())?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(260, 260)
        .quiet_zone(true)
        .dark_color(svg::Color("#0b1220"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "tapsay".into())
}

// ------------------------------------------------------------------ server

pub fn restart(shared: &Arc<Shared>) {
    let cfg = shared.cfg.lock().unwrap().clone();
    {
        // Dropping the previous handle aborts the listener and unregisters mDNS.
        let mut guard = shared.lan.lock().unwrap();
        *guard = None;
    }
    if !cfg.lan_enabled {
        *shared.lan_error.lock().unwrap() = None;
        return;
    }
    match start(shared.clone(), cfg) {
        Ok(handle) => {
            log::info(&format!("LAN bridge listening on port {}", handle.port));
            *shared.lan.lock().unwrap() = Some(handle);
            *shared.lan_error.lock().unwrap() = None;
        }
        Err(e) => {
            log::error(&format!("LAN bridge failed: {e:#}"));
            *shared.lan_error.lock().unwrap() = Some(format!("{e:#}"));
        }
    }
}

/// Port actually in use, if the bridge is running.
pub fn active_port(shared: &Shared) -> Option<u16> {
    shared.lan.lock().unwrap().as_ref().map(|h| h.port)
}

pub fn start(shared: Arc<Shared>, cfg: Config) -> anyhow::Result<LanHandle> {
    let secret = decode_secret(&cfg.pair_secret)
        .ok_or_else(|| anyhow::anyhow!("配对密钥无效，请在设置里重新生成"))?;

    // Bind synchronously so a busy port is reported to the caller instead of vanishing.
    let mut bound = None;
    let mut last_err = None;
    for offset in 0..8u16 {
        let port = cfg.lan_port.saturating_add(offset);
        match std::net::TcpListener::bind(("0.0.0.0", port)) {
            Ok(listener) => {
                bound = Some((listener, port));
                break;
            }
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        }
    }
    let (std_listener, port) = bound.ok_or_else(|| {
        anyhow::anyhow!(
            "端口 {} 不可用：{}",
            cfg.lan_port,
            last_err.map(|e| e.to_string()).unwrap_or_default()
        )
    })?;
    std_listener.set_nonblocking(true)?;

    let pair_id = cfg.pair_id.clone();
    let (shutdown_tx, shutdown_rx_template) = watch::channel(false);
    let task = tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(e) => {
                log::error(&format!("LAN listener setup failed: {e}"));
                return;
            }
        };
        loop {
            match listener.accept().await {
                Ok((stream, peer)) => {
                    let shared = shared.clone();
                    let secret = secret.clone();
                    let pair_id = pair_id.clone();
                    let shutdown_rx = shutdown_rx_template.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) =
                            handle_connection(shared, stream, peer, secret, pair_id, shutdown_rx)
                                .await
                        {
                            log::warn(&format!("phone connection {peer} ended: {e}"));
                        }
                    });
                }
                Err(e) => {
                    log::warn(&format!("LAN accept failed: {e}"));
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
            }
        }
    });

    let daemon = match register_mdns(port, &cfg.pair_id, resolve_host(&cfg).as_deref()) {
        Ok(d) => d,
        Err(e) => {
            log::warn(&format!("mDNS registration failed: {e:#}"));
            None
        }
    };

    Ok(LanHandle {
        task,
        shutdown_tx,
        daemon,
        port,
    })
}

fn register_mdns(
    port: u16,
    pair_id: &str,
    advertise: Option<&str>,
) -> anyhow::Result<Option<mdns_sd::ServiceDaemon>> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let host = hostname();
    let safe_host: String = host
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let instance = format!("TapSay-{safe_host}");
    let host_name = format!("tapsay-{safe_host}.local.");
    let mut txt = std::collections::HashMap::new();
    txt.insert("id".to_string(), pair_id.to_string());
    txt.insert("v".to_string(), "1".to_string());
    txt.insert("name".to_string(), host.clone());
    let info = match advertise {
        // Advertising one known-good LAN address keeps phones away from VPN/link-local
        // addresses that the PC happens to also own (e.g. Tailscale's 100.64/10).
        Some(ip) => {
            log::info(&format!("mDNS advertises {ip}:{port}"));
            mdns_sd::ServiceInfo::new(SERVICE_TYPE, &instance, &host_name, ip, port, Some(txt))?
        }
        None => {
            log::warn("no LAN IPv4 found; mDNS falls back to advertising every address");
            mdns_sd::ServiceInfo::new(SERVICE_TYPE, &instance, &host_name, "", port, Some(txt))?
                .enable_addr_auto()
        }
    };
    daemon.register(info)?;
    log::info(&format!("mDNS advertised {instance} on {port}"));
    Ok(Some(daemon))
}

async fn handle_connection(
    shared: Arc<Shared>,
    stream: TcpStream,
    peer: SocketAddr,
    secret: Vec<u8>,
    pair_id: String,
    mut shutdown_rx: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    if *shutdown_rx.borrow() {
        return Ok(());
    }
    stream.set_nodelay(true).ok();
    log::info(&format!("phone connecting from {peer}"));
    let mut ws = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::accept_async(stream),
    )
    .await
    .map_err(|_| anyhow::anyhow!("WebSocket 握手超时（10 秒）"))??;

    let auth_key = derive_key(&secret, "auth");
    let audio_key = derive_key(&secret, "audio");
    let audio_cipher = Aes256Gcm::new_from_slice(&audio_key)
        .expect("32-byte derived key is valid for AES-256-GCM");

    let mut nonce_prefix = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut nonce_prefix);
    let hello = serde_json::json!({
        "t": "hello",
        "v": 1,
        "id": pair_id,
        "n": B64.encode(nonce_prefix),
        "name": hostname(),
    });
    ws.send(Message::Text(hello.to_string())).await?;

    let expected = compute_proof(&auth_key, &nonce_prefix, &pair_id);
    let auth = tokio::select! {
        biased;
        _ = shutdown_rx.changed() => {
            let _ = ws.close(None).await;
            return Ok(());
        }
        res = tokio::time::timeout(Duration::from_secs(10), ws.next()) => {
            res.map_err(|_| anyhow::anyhow!("配对超时"))?
        }
    };
    let text = match auth {
        Some(Ok(Message::Text(t))) => t,
        _ => {
            let _ = ws.close(None).await;
            anyhow::bail!("未收到配对握手");
        }
    };
    let value: serde_json::Value = serde_json::from_str(&text)?;
    if value["t"] != "auth" {
        anyhow::bail!("握手消息类型不对");
    }
    let got = value["proof"]
        .as_str()
        .and_then(|s| B64.decode(s).ok())
        .unwrap_or_default();
    if !constant_time_eq(&got, &expected) {
        let _ = ws
            .send(Message::Text(r#"{"t":"deny"}"#.to_string()))
            .await;
        let _ = ws.close(None).await;
        anyhow::bail!("配对密钥不匹配（手机需要重新扫码）");
    }
    ws.send(Message::Text(r#"{"t":"ready","v":1}"#.to_string()))
        .await?;
    log::info(&format!("phone paired from {peer}"));

    let mut counter: u32 = 0;
    let mut recording = false;
    let mut revoked = false;

    loop {
        let frame = tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    revoked = true;
                    let _ = ws.close(None).await;
                    break;
                }
                continue;
            }
            next = ws.next() => match next {
                Some(Ok(f)) => f,
                _ => break,
            }
        };
        match frame {
            Message::Binary(data) => {
                if data.len() < 4 + 16 {
                    continue;
                }
                let seq = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                if seq <= counter {
                    log::warn(&format!("replayed audio frame #{seq} from {peer}"));
                    continue;
                }
                counter = seq;
                let mut nonce = [0u8; 12];
                nonce[..8].copy_from_slice(&nonce_prefix);
                nonce[8..].copy_from_slice(&seq.to_be_bytes());
                let Some(plain) = open(&audio_cipher, &nonce, &data[4..]) else {
                    log::warn(&format!("undecryptable frame from {peer}"));
                    continue;
                };
                if plain.is_empty() {
                    continue;
                }
                let body = &plain[1..];
                match plain[0] {
                    KIND_START => {
                        let ai_polish = body.first().copied() == Some(1);
                        let (reply_tx, reply_rx) = oneshot::channel();
                        let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Start {
                            ai_polish,
                            reply: reply_tx,
                        }));
                        let accepted = matches!(
                            tokio::time::timeout(Duration::from_secs(3), reply_rx).await,
                            Ok(Ok(true))
                        );
                        recording = accepted;
                        let answer = if accepted {
                            r#"{"t":"ready"}"#
                        } else {
                            r#"{"t":"busy"}"#
                        };
                        let _ = ws
                            .send(Message::Text(answer.to_string()))
                            .await;
                    }
                    KIND_STOP => {
                        recording = false;
                        let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Stop));
                    }
                    KIND_CANCEL => {
                        recording = false;
                        let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Cancel));
                    }
                    KIND_PCM => {
                        if body.len() >= 2 {
                            let pcm: Vec<i16> = body
                                .chunks_exact(2)
                                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                                .collect();
                            let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Pcm(pcm)));
                        }
                    }
                    KIND_TEXT => {
                        if let Ok(text) = std::str::from_utf8(body) {
                            if !text.is_empty() {
                                let _ = shared
                                    .engine_tx
                                    .send(Msg::Remote(RemoteMsg::Text(text.to_string())));
                            }
                        }
                    }
                    other => log::warn(&format!("unknown frame kind {other} from {peer}")),
                }
            }
            Message::Close(_) => break,
            // Elapsed-time pings are handled by tungstenite itself.
            _ => {}
        }
    }

    if recording {
        if revoked || *shutdown_rx.borrow() {
            // Pairing was revoked or LAN bridge disabled: discard in-flight dictation.
            let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Cancel));
        } else {
            // Phone vanished mid-dictation: keep what was said instead of dropping it.
            let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Stop));
        }
    }
    log::info(&format!(
        "phone disconnected: {peer}{}",
        if revoked { " (revoked/stopped)" } else { "" }
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> std::net::Ipv4Addr {
        text.parse().expect("valid ipv4 literal")
    }

    #[test]
    fn only_rfc1918_addresses_are_lan_addresses() {
        assert!(is_lan_ipv4(&ip("192.168.100.120")));
        assert!(is_lan_ipv4(&ip("10.1.2.3")));
        assert!(is_lan_ipv4(&ip("172.16.0.1")));
        assert!(is_lan_ipv4(&ip("172.31.255.255")));
        // Tailscale / CGNAT, the case that broke pairing on this machine.
        assert!(!is_lan_ipv4(&ip("100.88.109.51")));
        assert!(!is_lan_ipv4(&ip("100.64.0.1")));
        // Link-local, public, and just outside 172.16/12.
        assert!(!is_lan_ipv4(&ip("169.254.13.168")));
        assert!(!is_lan_ipv4(&ip("8.8.8.8")));
        assert!(!is_lan_ipv4(&ip("172.32.0.1")));
    }

    #[test]
    fn the_advertised_address_is_always_a_lan_address() {
        if let Some(text) = local_ipv4() {
            assert!(
                is_lan_ipv4(&ip(&text)),
                "picked {text}, which a phone cannot route to"
            );
        }
    }
}
