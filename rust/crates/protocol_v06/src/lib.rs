//! Strictly kernelized SolunarDesk 0.6.x (Protocol A) viewer kernel.
//!
//! All wire-level details of Protocol A stay inside this crate. Callers interact
//! solely through [`ProtocolConfig`], [`ProtocolSessionHandle`], [`KernelEvent`],
//! and [`KernelCommand`].

mod addr_mangle;
mod blake2b;
mod client;
mod framing;
pub mod kcp_transport;
pub mod kernel;
mod signal;
pub mod signal_v2;
pub mod slnp_transport;
pub mod stun_punch;
mod wire;

pub use client::spawn_session;
pub use kernel::{
    EncodedFrame, KernelCommand, KernelEvent, KernelState, ProtocolConfig, ProtocolSessionHandle,
    RemoteDisplay, RemotePeerInfo, TransportKind, VideoCodec, DEFAULT_DIRECT_PORT,
    DEFAULT_RELAY_PORT, DEFAULT_RENDEZVOUS_PORT, DEFAULT_SIGNAL_KEY, DEFAULT_SIGNAL_SERVER,
};
pub use signal_v2::{clear_pinned_host_key, query_online_peers, DEFAULT_SIGNAL_V2_URL};
