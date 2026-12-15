mod client;
mod frame;
mod server;

pub use client::{AgentError, CallWake, Client};
pub use frame::{FromAgent, Json, PROTOCOL, ToAgent, read_frame, write_frame};
pub use server::{Call, Events, serve};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
