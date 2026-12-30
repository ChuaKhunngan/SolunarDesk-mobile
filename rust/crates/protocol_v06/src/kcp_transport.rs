//! Clean-room MPL-2.0 KCP-over-UDP transport & dedicated encrypted input sibling lane
//! interoperable with SolunarDesk 1.0.0 (`kcp-sys` + `rd-input-lane-v1`).

use crate::framing::{
    KxTranscript, ProtocolReader, ProtocolStream, ProtocolWriter, StreamCipher,
};
use bytes::{Bytes, BytesMut};
use kcp_sys::endpoint::KcpEndpoint;
use kcp_sys::ffi_safe::KcpConfig;
use kcp_sys::packet_def::KcpPacketHeader;
use kcp_sys::stream::KcpStream;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};

const INPUT_LANE_READY: &[u8] = b"rd-input-ready-v1";
const INPUT_LANE_HELLO: &[u8] = b"rd-input-lane-v1";
const INPUT_LANE_INITIATOR_PK: &[u8; 32] = b"rustdesk direct input client v1!";
const INPUT_LANE_RESPONDER_PK: &[u8; 32] = b"rustdesk direct input server v1!";
const INPUT_LANE_TIMEOUT: Duration = Duration::from_secs(3);

/// Keeps the underlying KCP UDP TX/RX background tasks alive for the lifetime of the session.
pub struct KcpSessionGuard {
    _endpoint: Arc<KcpEndpoint>,
    stop_tx: Option<oneshot::Sender<()>>,
}

impl Drop for KcpSessionGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Handle for opening a dedicated encrypted KCP sibling lane (`LANE_INPUT`) over
/// the same punched UDP socket so keyboard/mouse/gamepad input never contends with video frames.
#[derive(Clone)]
pub struct KcpSiblingHandle {
    endpoint: Arc<KcpEndpoint>,
    local_addr: SocketAddr,
}

impl KcpSiblingHandle {
    /// Connects a sibling KCP stream, enables v1 split XSalsa20-Poly1305 encryption
    /// bound to the session master key, and completes the `rd-input-ready-v1`/`rd-input-lane-v1`
    /// handshake with the SolunarDesk 1.0.0 host.
    pub async fn open_input_lane(
        &self,
        session_master_key: [u8; 32],
    ) -> Result<(ProtocolReader, ProtocolWriter), String> {
        let conn_id = self
            .endpoint
            .connect(INPUT_LANE_TIMEOUT, 0, 0, Bytes::new())
            .await
            .map_err(|e| format!("kcp sibling connect failed: {e}"))?;
        let raw = KcpStream::new(&self.endpoint, conn_id)
            .ok_or_else(|| "kcp sibling stream creation failed".to_string())?;
        let mut stream = ProtocolStream::from_kcp(raw, self.local_addr);
        let cipher = StreamCipher::new_v1_split(
            session_master_key,
            true,
            &KxTranscript {
                initiator_pk: INPUT_LANE_INITIATOR_PK,
                responder_pk: INPUT_LANE_RESPONDER_PK,
                advertised: 1,
                picked: 1,
            },
        )
        .map_err(|e| format!("input lane cipher init failed: {e}"))?;
        stream.enable_cipher(cipher);

        let ready = stream
            .recv_frame_timeout(INPUT_LANE_TIMEOUT)
            .await
            .map_err(|e| format!("input lane ready read failed: {e}"))?
            .ok_or_else(|| "input lane ready timed out".to_string())?;
        if ready.as_slice() != INPUT_LANE_READY {
            return Err("input lane host ready token mismatch".to_string());
        }
        tokio::time::timeout(INPUT_LANE_TIMEOUT, stream.send_frame(INPUT_LANE_HELLO))
            .await
            .map_err(|_| "input lane hello send timed out".to_string())?
            .map_err(|e| format!("input lane hello send failed: {e}"))?;
        Ok(stream.into_split())
    }
}

/// Enlarges OS UDP socket send/receive buffers (up to 2 MiB, stepping down gracefully)
/// so high-bitrate video bursts do not drop in the Android/Linux kernel buffer.
pub fn tune_udp_socket_buffers(socket: &UdpSocket) {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        const CANDIDATES: [i32; 4] = [2 * 1024 * 1024, 1024 * 1024, 512 * 1024, 256 * 1024];
        let fd = socket.as_raw_fd();
        for &opt in &[libc::SO_SNDBUF, libc::SO_RCVBUF] {
            for &sz in &CANDIDATES {
                let val = sz as libc::c_int;
                let rc = unsafe {
                    libc::setsockopt(
                        fd,
                        libc::SOL_SOCKET,
                        opt,
                        (&val as *const libc::c_int) as *const libc::c_void,
                        std::mem::size_of::<libc::c_int>() as libc::socklen_t,
                    )
                };
                if rc == 0 {
                    break;
                }
            }
        }
    }
}

fn configure_endpoint(endpoint: &mut KcpEndpoint, is_lan: bool) {
    endpoint.set_kcp_config_factory(Box::new(move |conv| {
        let mut cfg = KcpConfig::new_turbo(conv);
        if is_lan {
            cfg.mtu = Some(1360);
            cfg.sndwnd = Some(2048);
            cfg.rcvwnd = Some(2048);
            cfg.interval = Some(2);
            cfg.nodelay = Some(1);
            cfg.resend = Some(2);
            cfg.nc = Some(1);
        } else {
            cfg.mtu = Some(1280);
            cfg.sndwnd = Some(1024);
            cfg.rcvwnd = Some(1024);
            cfg.interval = Some(5);
            cfg.nodelay = Some(1);
            cfg.resend = Some(4);
            cfg.nc = Some(1);
        }
        cfg
    }));
}

fn spawn_kcp_io(
    udp: Arc<UdpSocket>,
    input: mpsc::Sender<kcp_sys::packet_def::KcpPacket>,
    mut output: mpsc::Receiver<kcp_sys::packet_def::KcpPacket>,
    stop_rx: oneshot::Receiver<()>,
) {
    tune_udp_socket_buffers(&udp);
    let (stop_tx, stop_watch) = watch::channel(false);
    let mut stop_tx_loop = stop_watch.clone();
    let mut stop_rx_loop = stop_watch;

    tokio::spawn(async move {
        let _ = stop_rx.await;
        let _ = stop_tx.send(true);
    });

    let udp_tx = udp.clone();
    tokio::spawn(async move {
        loop {
            let pkt = tokio::select! {
                biased;
                _ = stop_tx_loop.changed() => break,
                item = output.recv() => match item {
                    Some(p) => p,
                    None => break,
                }
            };
            let raw = pkt.inner();
            if udp_tx.send(&raw).await.is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    });

    tokio::spawn(async move {
        let mut buf = vec![0u8; 2048];
        loop {
            let res = tokio::select! {
                biased;
                _ = stop_rx_loop.changed() => break,
                r = udp.recv_from(&mut buf) => r,
            };
            match res {
                Ok((size, _)) => {
                    if size < std::mem::size_of::<KcpPacketHeader>() {
                        continue;
                    }
                    if input
                        .send(BytesMut::from(&buf[..size]).into())
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
        }
    });
}

/// Connects a KCP stream over a punched UDP socket and returns the framed primary
/// `ProtocolStream`, a lifetime `KcpSessionGuard`, and a `KcpSiblingHandle` for
/// opening the dedicated encrypted input lane.
pub async fn connect_kcp_over_udp(
    udp: Arc<UdpSocket>,
    peer: SocketAddr,
    is_lan: bool,
    handshake_timeout: Duration,
) -> Result<(ProtocolStream, KcpSessionGuard, KcpSiblingHandle), String> {
    udp.connect(peer)
        .await
        .map_err(|e| format!("udp connect({peer}) failed: {e}"))?;
    let local_addr = udp
        .local_addr()
        .unwrap_or_else(|_| "0.0.0.0:0".parse().unwrap());

    let mut endpoint = KcpEndpoint::new();
    configure_endpoint(&mut endpoint, is_lan);
    endpoint.run().await;

    let input = endpoint.input_sender();
    let output = endpoint
        .output_receiver()
        .ok_or_else(|| "kcp output receiver unavailable".to_string())?;
    let (stop_tx, stop_rx) = oneshot::channel();
    spawn_kcp_io(udp, input, output, stop_rx);

    let conn_id = endpoint
        .connect(handshake_timeout, 0, 0, Bytes::new())
        .await
        .map_err(|e| format!("kcp connect({peer}) failed: {e}"))?;
    let raw = KcpStream::new(&endpoint, conn_id)
        .ok_or_else(|| "failed to build KcpStream".to_string())?;
    let endpoint = Arc::new(endpoint);
    let sibling = KcpSiblingHandle {
        endpoint: endpoint.clone(),
        local_addr,
    };
    let guard = KcpSessionGuard {
        _endpoint: endpoint,
        stop_tx: Some(stop_tx),
    };
    Ok((ProtocolStream::from_kcp(raw, local_addr), guard, sibling))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn kcp_over_udp_primary_and_encrypted_input_lane_roundtrip() {
        let host_udp = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let ctrl_udp = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let host_addr = host_udp.local_addr().unwrap();
        let ctrl_addr = ctrl_udp.local_addr().unwrap();

        let master_key = [0x5Au8; 32];

        let host_task = tokio::spawn(async move {
            host_udp.connect(ctrl_addr).await.unwrap();
            let mut ep = KcpEndpoint::new();
            configure_endpoint(&mut ep, true);
            ep.run().await;
            let input = ep.input_sender();
            let output = ep.output_receiver().unwrap();
            let (stop_tx, stop_rx) = oneshot::channel();
            spawn_kcp_io(host_udp, input, output, stop_rx);

            // Accept primary stream
            let cid = tokio::time::timeout(Duration::from_secs(3), ep.accept())
                .await
                .unwrap()
                .unwrap();
            let mut primary =
                ProtocolStream::from_kcp(KcpStream::new(&ep, cid).unwrap(), host_addr);
            let msg = primary.recv_frame().await.unwrap();
            assert_eq!(msg, b"video-hello");
            primary.send_frame(b"video-ack").await.unwrap();

            // Accept encrypted input sibling lane
            let sid = tokio::time::timeout(Duration::from_secs(3), ep.accept())
                .await
                .unwrap()
                .unwrap();
            let mut input_stream =
                ProtocolStream::from_kcp(KcpStream::new(&ep, sid).unwrap(), host_addr);
            let cipher = StreamCipher::new_v1_split(
                master_key,
                false,
                &KxTranscript {
                    initiator_pk: INPUT_LANE_INITIATOR_PK,
                    responder_pk: INPUT_LANE_RESPONDER_PK,
                    advertised: 1,
                    picked: 1,
                },
            )
            .unwrap();
            input_stream.enable_cipher(cipher);
            input_stream.send_frame(INPUT_LANE_READY).await.unwrap();
            assert_eq!(input_stream.recv_frame().await.unwrap(), INPUT_LANE_HELLO);
            let key_event = input_stream.recv_frame().await.unwrap();
            assert_eq!(key_event, b"mouse-click-1");
            let _ = stop_tx.send(());
        });

        let (mut primary, _guard, sibling) =
            connect_kcp_over_udp(ctrl_udp, host_addr, true, Duration::from_secs(3))
                .await
                .unwrap();
        primary.send_frame(b"video-hello").await.unwrap();
        assert_eq!(primary.recv_frame().await.unwrap(), b"video-ack");

        let (_in_rd, mut in_wr) = sibling.open_input_lane(master_key).await.unwrap();
        in_wr.send_frame(b"mouse-click-1").await.unwrap();
        host_task.await.unwrap();
    }
}
