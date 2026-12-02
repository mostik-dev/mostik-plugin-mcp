//! «MCP для агентов», «MCP for agents»: tools that let an AI agent read the Telemost chats the user
//! allowed, over MCP through Mostik.
//!
//! A stub: the plugin has no tools yet.

use mostik_plugin_api::Manifest;
use mostik_plugin_api::guest::{Plugin, export_plugin};

struct Mcp;

impl Plugin for Mcp {
    fn manifest() -> Manifest {
        Manifest {
            // Mostik takes `dev.mostik.*` only once it allows it to the organization's key.
            id: "dev.mostik.mcp".into(),
            name: "MCP for agents".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            description: "AI agents (MCP) read the chats you allowed.".into(),
            ..Manifest::default()
        }
    }
}

export_plugin!(Mcp);
