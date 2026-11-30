//! Transport-agnostic AI control plane: `Service` plus its MCP and REST adapters.
//! The renderer is injected as a `ragatta_capture::Capturer`; the `ragatta-api` binary (feature `engine`) wires in Bevy.

pub mod mcp;
pub mod mcp_http;
pub mod rest;
pub mod service;
