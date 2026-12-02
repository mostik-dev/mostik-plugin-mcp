//! «MCP для агентов», «MCP for agents»: tools that let an AI agent read, wait for and write messages in the
//! Telemost chats the user allowed. Mostik speaks MCP with the agent and calls the plugin with the checked
//! arguments; the plugin reads chats only through Mostik, keeps nothing between calls and sends nothing
//! itself: a message for a chat is an answer, and what becomes of it is Mostik's and the user's to decide.

mod artifact;
mod cues;
#[cfg(test)]
mod fake;
mod lang;
mod manifest;
mod refs;
mod text;
mod time;
mod work;

use mostik_plugin_api::Manifest;
use mostik_plugin_api::guest::{Plugin, export_plugin};

pub use manifest::manifest;

struct Mcp;

impl Plugin for Mcp {
    fn manifest() -> Manifest {
        manifest()
    }
}

export_plugin!(Mcp);

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::{PluginReply, guest};

    #[test]
    fn the_manifest_is_in_the_language_of_the_call() {
        for (call, name) in [
            (r#"{"call":"manifest","lang":"ru"}"#, "MCP для агентов"),
            (r#"{"call":"manifest","lang":"en"}"#, "MCP for agents"),
            (r#"{"call":"manifest"}"#, "MCP for agents"),
            (r#"{"call":"manifest","lang":"fr"}"#, "MCP for agents"),
        ] {
            let PluginReply::Manifest { manifest } = guest::handle::<Mcp>(call.as_bytes()) else {
                panic!("{call}");
            };
            assert_eq!(
                (manifest.id.as_str(), manifest.name.as_str()),
                ("agents.mcp", name),
                "{call}"
            );
            assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
        }
    }
}
