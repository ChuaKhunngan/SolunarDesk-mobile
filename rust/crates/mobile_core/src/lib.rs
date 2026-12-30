//! Clean-room mobile viewer session core & C-ABI FFI entrypoints.

pub mod crypto;
pub mod ffi;
#[cfg(target_os = "android")]
pub mod jni_bridge;
pub mod session;
pub mod signal;
pub mod slnp_client;
pub mod transport;

pub use session::{ConnectSpec, SessionPhase, SessionRegistry, TelemetrySnapshot};
pub use transport::{TransportKind, ViewerTransport};
