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
mod tools;
mod work;

use mostik_plugin_api::guest::{self, Answer, FilePart, Found, Page, Plugin, export_plugin};
use mostik_plugin_api::{ChatView, Clock, Heard, Manifest, MemberView, ToolArgs};

pub use manifest::manifest;
use time::Now;
use work::Host;

/// Mostik itself.
struct Mostik;

impl Host for Mostik {
    fn chats(&mut self) -> Result<Vec<ChatView>, String> {
        guest::chats()
    }

    fn history(&mut self, chat: &str, before: Option<u64>, limit: u16) -> Result<Page, String> {
        guest::history_page(chat, before, limit)
    }

    fn after(&mut self, chat: &str, after: u64, limit: u16) -> Result<Page, String> {
        guest::after_page(chat, after, limit)
    }

    fn thread(&mut self, chat: &str, thread: u64, before: Option<u64>, limit: u16) -> Result<Page, String> {
        guest::thread_page(chat, thread, before, limit)
    }

    fn search(&mut self, chats: &[String], query: &str, limit: u16) -> Result<Found, String> {
        guest::search(chats, query, limit)
    }

    fn members(&mut self, chat: &str) -> Result<(Vec<MemberView>, bool), String> {
        guest::members(chat)
    }

    fn file(
        &mut self,
        chat: &str,
        thread: Option<u64>,
        ts: u64,
        file: u16,
        offset: u32,
        limit: u32,
    ) -> Result<FilePart, String> {
        guest::file_text(chat, thread, ts, file, offset, limit)
    }
}

struct Mcp;

impl Plugin for Mcp {
    fn manifest() -> Manifest {
        manifest()
    }

    fn act(name: &str, args: &ToolArgs, now: Clock) -> Result<Answer, String> {
        tools::act(&mut Mostik, name, args, Now(now))
    }

    fn heard(name: &str, args: &ToolArgs, heard: &Heard, now: Clock) -> Result<String, String> {
        tools::heard(&mut Mostik, name, args, heard, Now(now))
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
