//! Strictly kernelized SolunarDesk 0.6.x (Protocol A) viewer kernel.
//!
//! All wire-level details of Protocol A stay inside this crate. Callers interact
//! solely through [`ProtocolConfig`], [`ProtocolSessionHandle`], [`KernelEvent`],
//! and [`KernelCommand`].

mod addr_mangle;
mod blake2b;
mod client;
mod framing;
pub mod kernel;
mod signal;
mod wire;

pub use client::spawn_session;
pub use kernel::{
    EncodedFrame, KernelCommand, KernelEvent, KernelState, ProtocolConfig, ProtocolSessionHandle,
    RemoteDisplay, RemotePeerInfo, TransportKind, VideoCodec, DEFAULT_DIRECT_PORT,
    DEFAULT_RELAY_PORT, DEFAULT_RENDEZVOUS_PORT, DEFAULT_SIGNAL_KEY, DEFAULT_SIGNAL_SERVER,
};
