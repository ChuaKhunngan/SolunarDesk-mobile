//! Clean-room Protocol A E2EE handshake, authentication, and async session runner.

use crate::framing::{KxTranscript, ProtocolReader, ProtocolTcpStream, ProtocolWriter, StreamCipher, KX_VERSION_LATEST};
use crate::kernel::{
    KernelCommand, KernelEvent, KernelState, ProtocolConfig, ProtocolSessionHandle,
    RemotePeerInfo,
};
use crate::signal::establish_transport;
use crate::wire::{
    decode_id_pk_proto, decode_session_message, encode_clipboard_text, encode_gamepad_payload,
    encode_key_event, encode_login_request, encode_mouse_event, encode_option_message,
    encode_public_key_message, encode_refresh_video, encode_restart_remote_device,
    encode_switch_display, encode_test_delay_message, encode_toggle_privacy_mode, LoginResultMsg,
    SessionInbound,
};
use base64::Engine;
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("signal error: {0}")]
    Signal(#[from] crate::signal::SignalError),
    #[error("framing error: {0}")]
    Framing(#[from] crate::framing::FramingError),
    #[error("invalid signal public key")]
    InvalidSignalKey,
    #[error("ed25519 signature verification failed")]
    SignatureInvalid,
    #[error("peer identity mismatch (expected {expected}, got {actual})")]
    PeerIdMismatch { expected: String, actual: String },
    #[error("unexpected handshake message")]
    UnexpectedHandshake,
    #[error("crypto_box seal failed")]
    BoxSealFailed,
    #[error("login rejected: {0}")]
    LoginRejected(String),
    #[error("handshake timed out")]
    Timeout,
}

/// Verifies a libsodium `crypto_sign` blob (64-byte Ed25519 signature || message) and returns the inner message.
fn open_ed25519_signed<'a>(blob: &'a [u8], pk_bytes: &[u8; 32]) -> Result<&'a [u8], ClientError> {
    if blob.len() < 64 {
        return Err(ClientError::SignatureInvalid);
    }
    let vk = VerifyingKey::from_bytes(pk_bytes).map_err(|_| ClientError::SignatureInvalid)?;
    let sig_arr: [u8; 64] = blob[..64]
        .try_into()
        .map_err(|_| ClientError::SignatureInvalid)?;
    let sig = Signature::from_bytes(&sig_arr);
    let msg = &blob[64..];
    vk.verify(msg, &sig)
        .map_err(|_| ClientError::SignatureInvalid)?;
    Ok(msg)
}

fn decode_signal_root_key(key_b64: &str) -> Result<[u8; 32], ClientError> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(key_b64.trim())
        .map_err(|_| ClientError::InvalidSignalKey)?;
    if raw.len() != 32 {
        return Err(ClientError::InvalidSignalKey);
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&raw);
    Ok(arr)
}

/// Performs the peer-authenticated X25519 + XSalsa20-Poly1305 handshake.
/// Returns `Ok(Some(master_key))` when E2EE is established, or `Ok(None)` on unsigned direct IP.
async fn perform_e2ee_handshake(
    peer_id: &str,
    signed_id_pk: &[u8],
    preverified_peer_pk: Option<[u8; 32]>,
    signal_key_b64: &str,
    stream: &mut ProtocolTcpStream,
    transport: crate::kernel::TransportKind,
) -> Result<Option<[u8; 32]>, ClientError> {
    let peer_ed25519_pk = if let Some(pk) = preverified_peer_pk {
        pk
    } else {
        if signed_id_pk.is_empty() {
            // Direct IP or unsigned path: send an empty Message so peer advances to Hash.
            stream.send_frame(&[]).await?;
            return Ok(None);
        }
        let root_pk = decode_signal_root_key(signal_key_b64)?;
        let id_pk_bytes = open_ed25519_signed(signed_id_pk, &root_pk)?;
        let id_pk = decode_id_pk_proto(id_pk_bytes).ok_or(ClientError::UnexpectedHandshake)?;
        if id_pk.id != peer_id || id_pk.pk.len() != 32 {
            return Err(ClientError::PeerIdMismatch {
                expected: peer_id.to_string(),
                actual: id_pk.id,
            });
        }
        let mut pk = [0u8; 32];
        pk.copy_from_slice(&id_pk.pk);
        pk
    };

    let first_frame = stream
        .recv_frame_timeout(HANDSHAKE_TIMEOUT)
        .await?
        .ok_or(ClientError::Timeout)?;
    let Some(SessionInbound::SignedId(signed_ephemeral)) =
        decode_session_message(&first_frame, transport, false)
    else {
        return Err(ClientError::UnexpectedHandshake);
    };

    let eph_bytes = open_ed25519_signed(&signed_ephemeral, &peer_ed25519_pk)?;
    let eph = decode_id_pk_proto(eph_bytes).ok_or(ClientError::UnexpectedHandshake)?;
    if eph.id != peer_id || eph.pk.len() != 32 {
        return Err(ClientError::PeerIdMismatch {
            expected: peer_id.to_string(),
            actual: eph.id,
        });
    }
    let mut their_x25519_pk = [0u8; 32];
    their_x25519_pk.copy_from_slice(&eph.pk);

    let mut rng = rand::rngs::OsRng;
    let our_sk = BoxSecretKey::generate(&mut rng);
    let our_pk_bytes = *our_sk.public_key().as_bytes();
    let mut symmetric_key = [0u8; 32];
    rng.fill_bytes(&mut symmetric_key);

    let salsa_box = SalsaBox::new(&BoxPublicKey::from(their_x25519_pk), &our_sk);
    let zero_nonce = crypto_box::Nonce::from([0u8; 24]);
    let sealed_key = salsa_box
        .encrypt(&zero_nonce, symmetric_key.as_slice())
        .map_err(|_| ClientError::BoxSealFailed)?;

    let picked_kx = eph.kx_version.min(KX_VERSION_LATEST);
    let pk_msg = encode_public_key_message(&our_pk_bytes, &sealed_key, picked_kx);
    stream.send_frame(&pk_msg).await?;

    let cipher = if picked_kx >= 1 {
        StreamCipher::new_v1_split(
            symmetric_key,
            true,
            &KxTranscript {
                initiator_pk: &our_pk_bytes,
                responder_pk: &their_x25519_pk,
                advertised: eph.kx_version,
                picked: picked_kx,
            },
        )?
    } else {
        StreamCipher::new_v0(symmetric_key)
    };
    stream.enable_cipher(cipher);
    Ok(Some(symmetric_key))
}

fn compute_password_digest(password: &str, salt: &str, challenge: &str) -> Vec<u8> {
    if password.is_empty() {
        return Vec::new();
    }
    let mut h1 = Sha256::new();
    h1.update(password.as_bytes());
    h1.update(salt.as_bytes());
    let stage1 = h1.finalize();

    let mut h2 = Sha256::new();
    h2.update(stage1);
    h2.update(challenge.as_bytes());
    h2.finalize().to_vec()
}

/// Spawns a fully isolated Protocol A session task and returns its decoupled command/event channels.
pub fn spawn_session(cfg: ProtocolConfig) -> ProtocolSessionHandle {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (evt_tx, evt_rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        if let Err(err) = run_session_loop(cfg, cmd_rx, evt_tx.clone()).await {
            let _ = evt_tx.send(KernelEvent::Error(err.to_string()));
        }
        let _ = evt_tx.send(KernelEvent::StateChanged(KernelState::Disconnected));
    });

    ProtocolSessionHandle { cmd_tx, evt_rx }
}

async fn run_session_loop(
    cfg: ProtocolConfig,
    mut cmd_rx: mpsc::UnboundedReceiver<KernelCommand>,
    evt_tx: mpsc::UnboundedSender<KernelEvent>,
) -> Result<(), ClientError> {
    let _ = evt_tx.send(KernelEvent::StateChanged(KernelState::Connecting));
    let mut established = establish_transport(&cfg).await?;

    let _ = evt_tx.send(KernelEvent::StateChanged(KernelState::Handshaking));
    let master_key = perform_e2ee_handshake(
        &cfg.target,
        &established.signed_id_pk,
        established.peer_ed25519_pk,
        &cfg.signal_key,
        &mut established.stream,
        established.transport,
    )
    .await?;
    let secured = master_key.is_some();

    let _ = evt_tx.send(KernelEvent::StateChanged(KernelState::Authenticating));
    let (peer_info, direct_input_key) =
        authenticate_session(&cfg, &mut established.stream, established.transport, secured).await?;

    let _ = evt_tx.send(KernelEvent::Connected(peer_info));
    let _ = evt_tx.send(KernelEvent::StateChanged(KernelState::Streaming));

    let _kcp_guard = established.kcp_guard;
    let _slnp_guard = established.slnp_guard;
    let (mut reader, mut writer) = established.stream.into_split();
    let transport = established.transport;
    let (echo_tx, mut echo_rx) = mpsc::unbounded_channel::<Vec<u8>>();

    // On SLNP v2.0 or KCP-over-UDP sessions, asynchronously open the dedicated
    // encrypted priority-0 input lane ONLY when the host returned `direct_input_key`
    // in LoginResponse (confirming it spawned LANE_INPUT with that exact PSK).
    // Otherwise stay on the primary stream so input events are never dropped.
    let (input_lane_tx, mut input_lane_rx) =
        tokio::sync::oneshot::channel::<(Option<ProtocolReader>, ProtocolWriter)>();
    if let (Some(slnp_in), Some(key)) = (established.slnp_input, direct_input_key) {
        tokio::spawn(async move {
            if let Ok(in_wr) = slnp_in.open_input_lane(key).await {
                let _ = input_lane_tx.send((None, in_wr));
            }
        });
    } else if let (Some(sibling), Some(key)) = (established.kcp_sibling, direct_input_key) {
        tokio::spawn(async move {
            if let Ok((in_rd, in_wr)) = sibling.open_input_lane(key).await {
                let _ = input_lane_tx.send((Some(in_rd), in_wr));
            }
        });
    } else {
        drop(input_lane_tx);
    }

    // Full-duplex split: reader NEVER sits inside tokio::select! with commands,
    // preventing mid-frame read_exact cancellation that would desync the
    // length-prefixed XSalsa20-Poly1305 stream whenever input events are sent.
    let writer_evt_tx = evt_tx.clone();
    let writer_task = tokio::spawn(async move {
        let mut input_lane: Option<(Option<ProtocolReader>, ProtocolWriter)> = None;
        let mut input_lane_pending = true;
        let mut keepalive = tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs(10),
            Duration::from_secs(10),
        );
        keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let res: Result<(), ClientError> = loop {
            tokio::select! {
                biased;
                lane_res = &mut input_lane_rx, if input_lane_pending => {
                    input_lane_pending = false;
                    if let Ok(lane) = lane_res {
                        input_lane = Some(lane);
                    }
                }
                Some(raw_echo) = echo_rx.recv() => {
                    if let Err(e) = writer.send_frame(&raw_echo).await {
                        break Err(ClientError::Framing(e));
                    }
                }
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else {
                        break Ok(());
                    };
                    let send_res = match cmd {
                        KernelCommand::Mouse { mask, x, y, modifiers } => {
                            let bytes = encode_mouse_event(mask, x, y, &modifiers);
                            if let Some((_, ref mut in_wr)) = input_lane {
                                match in_wr.send_frame(&bytes).await {
                                    Ok(()) => Ok(()),
                                    Err(_) => {
                                        input_lane = None;
                                        writer.send_frame(&bytes).await
                                    }
                                }
                            } else {
                                writer.send_frame(&bytes).await
                            }
                        }
                        KernelCommand::Key { down, press, control_key, chr, unicode, seq, modifiers } => {
                            let bytes = encode_key_event(
                                down,
                                press,
                                control_key,
                                chr,
                                unicode,
                                seq.as_deref(),
                                &modifiers,
                            );
                            if let Some((_, ref mut in_wr)) = input_lane {
                                match in_wr.send_frame(&bytes).await {
                                    Ok(()) => Ok(()),
                                    Err(_) => {
                                        input_lane = None;
                                        writer.send_frame(&bytes).await
                                    }
                                }
                            } else {
                                writer.send_frame(&bytes).await
                            }
                        }
                        KernelCommand::Gamepad(payload) => {
                            let bytes = encode_gamepad_payload(&payload);
                            if let Some((_, ref mut in_wr)) = input_lane {
                                match in_wr.send_frame(&bytes).await {
                                    Ok(()) => Ok(()),
                                    Err(_) => {
                                        input_lane = None;
                                        writer.send_frame(&bytes).await
                                    }
                                }
                            } else {
                                writer.send_frame(&bytes).await
                            }
                        }
                        KernelCommand::UpdateOptions {
                            image_quality,
                            custom_fps,
                            disable_audio,
                            scene_policy,
                            fps_mode,
                            max_bitrate_kbps,
                            lock_after_session_end,
                            block_input,
                            mute_remote_speakers,
                        } => {
                            let bytes = encode_option_message(
                                image_quality,
                                custom_fps,
                                disable_audio,
                                scene_policy,
                                fps_mode,
                                max_bitrate_kbps,
                                lock_after_session_end,
                                block_input,
                                mute_remote_speakers,
                            );
                            writer.send_frame(&bytes).await
                        }
                        KernelCommand::TogglePrivacyMode(on) => {
                            let bytes = encode_toggle_privacy_mode(on);
                            writer.send_frame(&bytes).await
                        }
                        KernelCommand::RestartRemoteDevice => {
                            let bytes = encode_restart_remote_device();
                            writer.send_frame(&bytes).await
                        }
                        KernelCommand::SendClipboard(text) => {
                            let bytes = encode_clipboard_text(&text);
                            writer.send_frame(&bytes).await
                        }
                        KernelCommand::RefreshVideo(display) => {
                            let bytes = encode_refresh_video(display);
                            writer.send_frame(&bytes).await
                        }
                        KernelCommand::SwitchDisplay(display) => {
                            let bytes = encode_switch_display(display);
                            writer.send_frame(&bytes).await
                        }
                        KernelCommand::Close => {
                            break Ok(());
                        }
                    };
                    if let Err(e) = send_res {
                        break Err(ClientError::Framing(e));
                    }
                }
                _ = keepalive.tick() => {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    let ping = encode_test_delay_message(&crate::wire::TestDelayMsg {
                        time: now_ms,
                        from_client: true,
                        last_delay: 0,
                        target_bitrate: 0,
                    });
                    if let Err(e) = writer.send_frame(&ping).await {
                        break Err(ClientError::Framing(e));
                    }
                }
            }
        };
        if let Err(err) = res {
            let _ = writer_evt_tx.send(KernelEvent::Error(format!("write failed: {err}")));
        }
        let _ = writer.shutdown().await;
    });

    let read_res: Result<(), ClientError> = loop {
        let raw = match reader.recv_frame().await {
            Ok(bytes) => bytes,
            Err(e) => break Err(ClientError::Framing(e)),
        };
        if raw.is_empty() {
            continue;
        }
        if let Some(msg) = decode_session_message(&raw, transport, secured) {
            match msg {
                SessionInbound::VideoFrames(frames) => {
                    for frame in frames {
                        if evt_tx.send(KernelEvent::VideoFrame(frame)).is_err() {
                            writer_task.abort();
                            return Ok(());
                        }
                    }
                }
                SessionInbound::AudioFormat { sample_rate, channels } => {
                    let _ = evt_tx.send(KernelEvent::AudioFormat { sample_rate, channels });
                }
                SessionInbound::AudioFrame(data) => {
                    let _ = evt_tx.send(KernelEvent::AudioFrame(data));
                }
                SessionInbound::Clipboard(text) => {
                    let _ = evt_tx.send(KernelEvent::Clipboard(text));
                }
                SessionInbound::TestDelay(td) => {
                    if !td.from_client {
                        let echo = encode_test_delay_message(&td);
                        let _ = echo_tx.send(echo);
                    }
                    if td.last_delay > 0 {
                        let _ = evt_tx.send(KernelEvent::DelayTelemetry { rtt_ms: td.last_delay });
                    }
                }
                SessionInbound::BackNotification {
                    privacy_state,
                    block_input_state,
                } => {
                    let _ = evt_tx.send(KernelEvent::BackNotification {
                        privacy_state,
                        block_input_state,
                    });
                }
                SessionInbound::CloseReason(reason) => {
                    let _ = evt_tx.send(KernelEvent::CloseReason(reason));
                    break Ok(());
                }
                _ => {}
            }
        }
    };

    writer_task.abort();
    read_res
}

async fn authenticate_session(
    cfg: &ProtocolConfig,
    stream: &mut ProtocolTcpStream,
    transport: crate::kernel::TransportKind,
    secured: bool,
) -> Result<(RemotePeerInfo, Option<[u8; 32]>), ClientError> {
    let session_id: u64 = rand::random::<u64>().max(1);
    let mut login_sent = false;

    for _ in 0..16 {
        let raw = stream
            .recv_frame_timeout(HANDSHAKE_TIMEOUT)
            .await?
            .ok_or(ClientError::Timeout)?;
        if raw.is_empty() {
            continue;
        }
        let Some(msg) = decode_session_message(&raw, transport, secured) else {
            continue;
        };
        match msg {
            SessionInbound::Hash(h) => {
                let digest = compute_password_digest(&cfg.password, &h.salt, &h.challenge);
                let login = encode_login_request(
                    &cfg.target,
                    &digest,
                    &cfg.client_id,
                    &cfg.client_name,
                    session_id,
                    "0.9.1",
                    cfg.preferred_codec,
                    cfg.max_fps,
                    cfg.image_quality,
                    cfg.scene_policy,
                    cfg.fps_mode,
                    cfg.max_bitrate_kbps,
                    cfg.disable_audio,
                    cfg.lock_after_session_end,
                    cfg.mute_remote_speakers,
                );
                stream.send_frame(&login).await?;
                login_sent = true;
            }
            SessionInbound::LoginResponse(LoginResultMsg::PeerInfo {
                info,
                direct_input_key,
            }) => {
                return Ok((info, direct_input_key));
            }
            SessionInbound::LoginResponse(LoginResultMsg::Error(err)) => {
                return Err(ClientError::LoginRejected(err));
            }
            SessionInbound::TestDelay(td) if !td.from_client => {
                let echo = encode_test_delay_message(&td);
                stream.send_frame(&echo).await?;
            }
            SessionInbound::CloseReason(reason) => {
                return Err(ClientError::LoginRejected(reason));
            }
            _ => {
                if !login_sent {
                    continue;
                }
            }
        }
    }
    Err(ClientError::Timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_digest_is_deterministic_double_sha256() {
        let d = compute_password_digest("f5cw6v", "salt123", "chal456");
        assert_eq!(d.len(), 32);
        assert_eq!(d, compute_password_digest("f5cw6v", "salt123", "chal456"));
        assert_ne!(d, compute_password_digest("wrong", "salt123", "chal456"));
    }

    #[test]
    fn built_in_signal_key_decodes_to_32_bytes() {
        let pk = decode_signal_root_key(crate::kernel::DEFAULT_SIGNAL_KEY).unwrap();
        assert_eq!(pk.len(), 32);
    }
}
