//! Classic Bluetooth RFCOMM (SPP) microphone bridge for Windows.
//!
//! Uses native Win32 Winsock2 (`AF_BTH` / `BTHPROTO_RFCOMM`) + SDP registration
//! (`WSASetServiceW`) with zero extra drivers or third-party crates.
//!
//! Security model: trusts devices already paired with Windows via system Bluetooth
//! settings (link-layer encryption & device bonding), so no QR code is required.
//!
//! Wire framing over the RFCOMM byte stream:
//!   `[len: u32 big-endian][kind: u8][body: len - 1 bytes]`
//!   - `0x00` JSON control message (`{"t":"ready","v":1,"name":"..."}` / `{"t":"busy"}`)
//!   - `0x01` START
//!   - `0x02` STOP
//!   - `0x03` CANCEL
//!   - `0x04` PCM (16 kHz, 16-bit LE mono)

use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use tokio::sync::oneshot;
use windows_sys::core::GUID;
use windows_sys::Win32::Networking::WinSock::{
    accept, bind, closesocket, getsockname, listen, recv, send, shutdown, socket, WSACleanup,
    WSAGetLastError, WSASetServiceW, WSAStartup, CSADDR_INFO, INVALID_SOCKET, RNRSERVICE_DELETE,
    RNRSERVICE_REGISTER, SD_BOTH, SOCKET, SOCKET_ADDRESS, SOCK_STREAM, WSADATA, WSAQUERYSETW,
};

use crate::engine::{Msg, RemoteMsg};
use crate::log;
use crate::state::Shared;

/// Custom RFCOMM Service UUID shared with TapSayMic Android:
/// `9B4E7F21-3C8A-4D15-9E62-7A1B5C3D8E10`
const TAPSAY_BT_UUID: GUID = GUID {
    data1: 0x9B4E_7F21,
    data2: 0x3C8A,
    data3: 0x4D15,
    data4: [0x9E, 0x62, 0x7A, 0x1B, 0x5C, 0x3D, 0x8E, 0x10],
};

const AF_BTH: u16 = 32;
const BTHPROTO_RFCOMM: i32 = 3;
const BT_PORT_ANY: u32 = 0xFFFF_FFFF;
const NS_BTH: u32 = 16;

const KIND_JSON: u8 = 0;
const KIND_START: u8 = 1;
const KIND_STOP: u8 = 2;
const KIND_CANCEL: u8 = 3;
const KIND_PCM: u8 = 4;
const KIND_TEXT: u8 = 5;

const MAX_FRAME_LEN: usize = 64 * 1024;

/// Exact packed ABI of `SOCKADDR_BTH` from Windows `ws2bth.h` (30 bytes).
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct SockAddrBth {
    address_family: u16,
    bt_addr: u64,
    service_class_id: GUID,
    port: u32,
}

impl Default for SockAddrBth {
    fn default() -> Self {
        Self {
            address_family: AF_BTH,
            bt_addr: 0,
            service_class_id: GUID {
                data1: 0,
                data2: 0,
                data3: 0,
                data4: [0; 8],
            },
            port: 0,
        }
    }
}

pub struct BtHandle {
    stop: Arc<AtomicBool>,
    listen_sock: Arc<AtomicUsize>,
    active_clients: Arc<Mutex<Vec<Arc<AtomicUsize>>>>,
    thread: Option<JoinHandle<()>>,
    pub channel: u32,
}

impl Drop for BtHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let sock = self.listen_sock.swap(INVALID_SOCKET, Ordering::AcqRel);
        if sock != INVALID_SOCKET && sock != 0 {
            unsafe {
                closesocket(sock);
            }
        }
        // Wake all connected Bluetooth clients via shutdown(SD_BOTH); each client thread
        // closes its own socket handle exactly once on exit (no double-close).
        let clients = {
            let guard = self.active_clients.lock().unwrap();
            guard.clone()
        };
        for c in clients {
            let s = c.load(Ordering::Acquire);
            if s != INVALID_SOCKET && s != 0 {
                unsafe {
                    shutdown(s, SD_BOTH);
                }
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn active_channel(shared: &Arc<Shared>) -> Option<u32> {
    shared.bt.lock().unwrap().as_ref().map(|h| h.channel)
}

/// Starts or stops the RFCOMM Bluetooth bridge according to `cfg.bt_enabled`.
pub fn restart(shared: &Arc<Shared>) {
    // Drop any previous listener first so the SDP record and RFCOMM channel are freed.
    *shared.bt.lock().unwrap() = None;
    *shared.bt_error.lock().unwrap() = None;

    let enabled = shared.cfg.lock().unwrap().bt_enabled;
    if !enabled {
        log::info("Bluetooth bridge disabled");
        return;
    }

    match start_listener(shared.clone()) {
        Ok(handle) => {
            log::info(&format!(
                "Bluetooth RFCOMM bridge listening on channel {}",
                handle.channel
            ));
            *shared.bt.lock().unwrap() = Some(handle);
        }
        Err(msg) => {
            log::warn(&format!("Bluetooth bridge unavailable: {msg}"));
            *shared.bt_error.lock().unwrap() = Some(msg);
        }
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".into())
}

fn start_listener(shared: Arc<Shared>) -> Result<BtHandle, String> {
    unsafe {
        let mut wsa: WSADATA = std::mem::zeroed();
        if WSAStartup(0x0202, &mut wsa) != 0 {
            return Err("Winsock 初始化失败".into());
        }

        let sock = socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM);
        if sock == INVALID_SOCKET {
            let err = WSAGetLastError();
            WSACleanup();
            return Err(format!(
                "未检测到可用蓝牙适配器或蓝牙未开启（WSA {err}）"
            ));
        }

        let mut bind_addr = SockAddrBth {
            address_family: AF_BTH,
            bt_addr: 0,
            service_class_id: GUID {
                data1: 0,
                data2: 0,
                data3: 0,
                data4: [0; 8],
            },
            port: BT_PORT_ANY,
        };

        if bind(
            sock,
            &bind_addr as *const SockAddrBth as *const _,
            size_of::<SockAddrBth>() as i32,
        ) != 0
        {
            let err = WSAGetLastError();
            closesocket(sock);
            WSACleanup();
            return Err(format!(
                "未检测到可用蓝牙适配器或蓝牙未开启（bind WSA {err}）"
            ));
        }

        let mut addr_len = size_of::<SockAddrBth>() as i32;
        if getsockname(
            sock,
            &mut bind_addr as *mut SockAddrBth as *mut _,
            &mut addr_len,
        ) != 0
        {
            let err = WSAGetLastError();
            closesocket(sock);
            WSACleanup();
            return Err(format!("获取蓝牙通道失败（WSA {err}）"));
        }

        if listen(sock, 4) != 0 {
            let err = WSAGetLastError();
            closesocket(sock);
            WSACleanup();
            return Err(format!("蓝牙监听失败（WSA {err}）"));
        }

        let channel = bind_addr.port;
        let stop = Arc::new(AtomicBool::new(false));
        let listen_sock = Arc::new(AtomicUsize::new(sock));
        let active_clients: Arc<Mutex<Vec<Arc<AtomicUsize>>>> = Arc::new(Mutex::new(Vec::new()));
        let stop_bg = stop.clone();
        let listen_bg = listen_sock.clone();
        let clients_bg = active_clients.clone();

        let thread = std::thread::Builder::new()
            .name("bt-bridge".into())
            .spawn(move || {
                accept_loop(sock, bind_addr, shared, stop_bg, listen_bg, clients_bg);
            })
            .map_err(|e| {
                closesocket(sock);
                WSACleanup();
                format!("启动蓝牙线程失败：{e}")
            })?;

        Ok(BtHandle {
            stop,
            listen_sock,
            active_clients,
            thread: Some(thread),
            channel,
        })
    }
}

unsafe fn set_sdp_service(bound: &mut SockAddrBth, register: bool) -> bool {
    let mut name_w = wide_null("TapSay Mic");
    let mut comment_w = wide_null("TapSay Wireless Microphone (RFCOMM)");
    let mut uuid = TAPSAY_BT_UUID;

    let mut csaddr = CSADDR_INFO {
        LocalAddr: SOCKET_ADDRESS {
            lpSockaddr: bound as *mut SockAddrBth as *mut _,
            iSockaddrLength: size_of::<SockAddrBth>() as i32,
        },
        RemoteAddr: SOCKET_ADDRESS {
            lpSockaddr: null_mut(),
            iSockaddrLength: 0,
        },
        iSocketType: SOCK_STREAM,
        iProtocol: BTHPROTO_RFCOMM,
    };

    let mut qs: WSAQUERYSETW = std::mem::zeroed();
    qs.dwSize = size_of::<WSAQUERYSETW>() as u32;
    qs.lpszServiceInstanceName = name_w.as_mut_ptr();
    qs.lpServiceClassId = &mut uuid;
    qs.lpszComment = comment_w.as_mut_ptr();
    qs.dwNameSpace = NS_BTH;
    qs.dwNumberOfCsAddrs = 1;
    qs.lpcsaBuffer = &mut csaddr;

    let op = if register {
        RNRSERVICE_REGISTER
    } else {
        RNRSERVICE_DELETE
    };
    WSASetServiceW(&qs, op, 0) == 0
}

fn accept_loop(
    sock: SOCKET,
    mut bound: SockAddrBth,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    listen_sock: Arc<AtomicUsize>,
    active_clients: Arc<Mutex<Vec<Arc<AtomicUsize>>>>,
) {
    let sdp_ok = unsafe { set_sdp_service(&mut bound, true) };
    if !sdp_ok {
        let err = unsafe { WSAGetLastError() };
        log::warn(&format!("WSASetServiceW(REGISTER) failed: WSA {err}"));
    }

    while !stop.load(Ordering::Acquire) {
        let mut peer: SockAddrBth = SockAddrBth::default();
        let mut peer_len = size_of::<SockAddrBth>() as i32;
        let client = unsafe {
            accept(
                sock,
                &mut peer as *mut SockAddrBth as *mut _,
                &mut peer_len,
            )
        };
        if client == INVALID_SOCKET {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let err = unsafe { WSAGetLastError() };
            log::warn(&format!("Bluetooth accept failed: WSA {err}"));
            std::thread::sleep(std::time::Duration::from_millis(300));
            continue;
        }

        let addr = { peer.bt_addr };
        log::info(&format!("Bluetooth client connected ({addr:012X})"));
        let client_slot = Arc::new(AtomicUsize::new(client));
        {
            let mut guard = active_clients.lock().unwrap();
            guard.push(client_slot.clone());
        }
        let shared_c = shared.clone();
        let stop_c = stop.clone();
        let clients_c = active_clients.clone();
        let _ = std::thread::Builder::new()
            .name("bt-client".into())
            .spawn(move || handle_client(client, client_slot, addr, shared_c, stop_c, clients_c));
    }

    if sdp_ok {
        unsafe {
            let _ = set_sdp_service(&mut bound, false);
        }
    }
    let s = listen_sock.swap(INVALID_SOCKET, Ordering::AcqRel);
    if s != INVALID_SOCKET && s != 0 {
        unsafe {
            closesocket(s);
        }
    }
    unsafe {
        WSACleanup();
    }
    log::info("Bluetooth RFCOMM bridge stopped");
}

fn read_exact(sock: SOCKET, mut buf: &mut [u8]) -> bool {
    while !buf.is_empty() {
        let n = unsafe { recv(sock, buf.as_mut_ptr(), buf.len() as i32, 0) };
        if n <= 0 {
            return false;
        }
        buf = &mut buf[n as usize..];
    }
    true
}

fn write_all(sock: SOCKET, mut buf: &[u8]) -> bool {
    while !buf.is_empty() {
        let n = unsafe { send(sock, buf.as_ptr(), buf.len() as i32, 0) };
        if n <= 0 {
            return false;
        }
        buf = &buf[n as usize..];
    }
    true
}

fn send_json(sock: SOCKET, payload: &serde_json::Value) -> bool {
    let body = payload.to_string();
    let total_len = (1 + body.len()) as u32;
    let mut frame = Vec::with_capacity(4 + 1 + body.len());
    frame.extend_from_slice(&total_len.to_be_bytes());
    frame.push(KIND_JSON);
    frame.extend_from_slice(body.as_bytes());
    write_all(sock, &frame)
}

fn handle_client(
    sock: SOCKET,
    client_slot: Arc<AtomicUsize>,
    addr: u64,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    active_clients: Arc<Mutex<Vec<Arc<AtomicUsize>>>>,
) {
    let cleanup = |slot: &Arc<AtomicUsize>, list: &Arc<Mutex<Vec<Arc<AtomicUsize>>>>| {
        let s = slot.swap(INVALID_SOCKET, Ordering::AcqRel);
        {
            let mut guard = list.lock().unwrap();
            guard.retain(|entry| !Arc::ptr_eq(entry, slot));
        }
        if s != INVALID_SOCKET && s != 0 {
            unsafe {
                closesocket(s);
            }
        }
    };

    if stop.load(Ordering::Acquire) {
        cleanup(&client_slot, &active_clients);
        return;
    }

    let hello = serde_json::json!({
        "t": "ready",
        "v": 1,
        "name": computer_name(),
    });
    if !send_json(sock, &hello) {
        cleanup(&client_slot, &active_clients);
        return;
    }

    let mut in_session = false;
    let mut len_buf = [0u8; 4];

    while !stop.load(Ordering::Acquire) && read_exact(sock, &mut len_buf) {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > MAX_FRAME_LEN {
            log::warn(&format!("Bluetooth client sent invalid frame length {len}"));
            break;
        }
        let mut payload = vec![0u8; len];
        if !read_exact(sock, &mut payload) {
            break;
        }
        let kind = payload[0];
        let body = &payload[1..];

        match kind {
            KIND_START => {
                let ai_polish = body.first().copied() == Some(1);
                let (reply_tx, reply_rx) = oneshot::channel();
                let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Start {
                    ai_polish,
                    reply: reply_tx,
                }));
                let accepted = reply_rx.blocking_recv().unwrap_or(false);
                if accepted {
                    in_session = true;
                    if !send_json(sock, &serde_json::json!({ "t": "ready" })) {
                        break;
                    }
                } else if !send_json(sock, &serde_json::json!({ "t": "busy" })) {
                    break;
                }
            }
            KIND_PCM => {
                if !in_session || body.len() < 2 {
                    continue;
                }
                let samples: Vec<i16> = body
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Pcm(samples)));
            }
            KIND_STOP => {
                if in_session {
                    in_session = false;
                    let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Stop));
                }
            }
            KIND_CANCEL => {
                if in_session {
                    in_session = false;
                    let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Cancel));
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
            _ => {}
        }
    }

    let revoked = stop.load(Ordering::Acquire);
    if in_session {
        if revoked {
            let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Cancel));
        } else {
            let _ = shared.engine_tx.send(Msg::Remote(RemoteMsg::Stop));
        }
    }
    cleanup(&client_slot, &active_clients);
    let _ = null::<u8>();
    log::info(&format!(
        "Bluetooth client disconnected ({addr:012X}){}",
        if revoked { " (stopped)" } else { "" }
    ));
}
