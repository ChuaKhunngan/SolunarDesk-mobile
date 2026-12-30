//! Live end-to-end probe for Protocol A against a running SolunarDesk 0.6.x desktop host.
//!
//! Usage:
//!   cargo run -p protocol_v06 --example live_probe -- <target_id_or_ip> <password> [--relay]

use protocol_v06::{spawn_session, KernelCommand, KernelEvent, ProtocolConfig};
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: live_probe <target_id_or_ip> <password> [--relay]");
        std::process::exit(2);
    }
    let mut cfg = ProtocolConfig::new(&args[1], &args[2]);
    if args.iter().any(|a| a == "--relay") {
        cfg.force_relay = true;
    }

    println!(
        "[probe] target={} signal={} force_relay={}",
        cfg.target, cfg.signal_server, cfg.force_relay
    );
    let started = Instant::now();
    let mut session = spawn_session(cfg);

    let mut frame_count = 0usize;
    let mut keyframe_count = 0usize;
    let mut total_bytes = 0usize;
    let mut last_codec = None;
    let deadline = tokio::time::sleep(Duration::from_secs(12));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => {
                println!(
                    "[probe] window elapsed ({:.2}s): frames={} keyframes={} bytes={} codec={:?}",
                    started.elapsed().as_secs_f32(),
                    frame_count,
                    keyframe_count,
                    total_bytes,
                    last_codec
                );
                let _ = session.cmd_tx.send(KernelCommand::Close);
                break;
            }
            evt = session.evt_rx.recv() => {
                let Some(evt) = evt else {
                    break;
                };
                match evt {
                    KernelEvent::StateChanged(s) => {
                        println!("[probe +{:.2}s] state={:?}", started.elapsed().as_secs_f32(), s);
                    }
                    KernelEvent::Connected(pi) => {
                        println!(
                            "[probe +{:.2}s] CONNECTED transport={:?} secured={} host={} user={} platform={} ver={} displays={}",
                            started.elapsed().as_secs_f32(),
                            pi.transport,
                            pi.secured,
                            pi.hostname,
                            pi.username,
                            pi.platform,
                            pi.version,
                            pi.displays.len()
                        );
                        for (i, d) in pi.displays.iter().enumerate() {
                            println!(
                                "  display[{i}]: {}x{} at ({},{}) name='{}' online={}",
                                d.width, d.height, d.x, d.y, d.name, d.online
                            );
                        }
                        let _ = session.cmd_tx.send(KernelCommand::RefreshVideo(None));
                    }
                    KernelEvent::VideoFrame(f) => {
                        frame_count += 1;
                        if f.keyframe {
                            keyframe_count += 1;
                        }
                        total_bytes += f.data.len();
                        last_codec = Some(f.codec);
                        if frame_count <= 5 || frame_count % 30 == 0 {
                            println!(
                                "[probe +{:.2}s] video #{frame_count}: codec={:?} display={} key={} bytes={} pts={}",
                                started.elapsed().as_secs_f32(),
                                f.codec,
                                f.display,
                                f.keyframe,
                                f.data.len(),
                                f.pts
                            );
                        }
                        if frame_count >= 15 {
                            println!(
                                "[probe] SUCCESS: received {frame_count} live video frames ({keyframe_count} keyframes, {total_bytes} bytes) in {:.2}s",
                                started.elapsed().as_secs_f32()
                            );
                            let _ = session.cmd_tx.send(KernelCommand::Close);
                            break;
                        }
                    }
                    KernelEvent::AudioFormat { sample_rate, channels } => {
                        println!("[probe] audio format: {sample_rate}Hz {channels}ch");
                    }
                    KernelEvent::DelayTelemetry { rtt_ms } => {
                        println!("[probe] rtt={rtt_ms}ms");
                    }
                    KernelEvent::CloseReason(reason) => {
                        println!("[probe] peer closed: {reason}");
                        break;
                    }
                    KernelEvent::Error(err) => {
                        eprintln!("[probe] ERROR: {err}");
                        std::process::exit(1);
                    }
                    KernelEvent::AudioFrame(_)
                    | KernelEvent::Clipboard(_)
                    | KernelEvent::BackNotification { .. } => {}
                }
            }
        }
    }
}
